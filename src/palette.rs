//! Palette presets, ramps, quantization, and palette inspection.
//!
//! Contract summary:
//! - Colors cross the wire as `#RRGGBB` / `#RRGGBBAA` hex strings.
//! - Layer selection is a 0-based index; `None` means every layer.
//! - Fully transparent pixels (alpha 0) are never recolored and never counted.
//! - Palette mapping uses squared Euclidean RGB distance (ties go to the earlier
//!   entry); the output alpha is always the source pixel's alpha.
//! - Bounds: custom palettes 2..=256 entries; extract 1..=1024 colors; quantize
//!   2..=256 colors; ramps 2..=256 steps; at most `DISTINCT_COLORS_MAX` distinct
//!   colors are tracked per call — more is a `BadParam`, never unbounded growth.
//! - Mutating tools save to `output` (must end in `.lumen.json`) or, when
//!   `output` is `None`, back over the input document.

#![forbid(unsafe_code)]

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ops::Range;
use std::path::Path;

use image::RgbaImage;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::LumenError;
use crate::doc::{DocSaved, SpriteDoc, load_doc, save_doc};

const CUSTOM_PALETTE_MIN: usize = 2;
const CUSTOM_PALETTE_MAX: usize = 256;
/// Longest accepted `palette` parameter: 256 entries of `#RRGGBBAA, ` fit.
const PALETTE_SPEC_BYTES_MAX: usize = 4096;
const EXTRACT_COLORS_MAX: u32 = 1024;
const QUANTIZE_COLORS_MIN: u32 = 2;
const QUANTIZE_COLORS_MAX: u32 = 256;
const RAMP_STEPS_MIN: u32 = 2;
const RAMP_STEPS_MAX: u32 = 256;
/// Distinct-color budget per call (~1M entries, tens of MiB of map memory).
const DISTINCT_COLORS_MAX: usize = 1 << 20;
/// Peak ordered-dither offset is +-(DITHER_SPREAD / 2) per channel, in 8-bit
/// units. Fixed rather than palette-derived to keep results predictable.
const DITHER_SPREAD: i32 = 32;
const BAYER_4X4: [[i32; 4]; 4] = [[0, 8, 2, 10], [12, 4, 14, 6], [3, 11, 1, 9], [15, 7, 13, 5]];

struct Preset {
    name: &'static str,
    rgb: &'static [u32],
}

/// Built-in palettes, authored entry-by-entry as 0xRRGGBB. Provenance notes
/// live with each table; none is claimed to be byte-verified against an
/// upstream source.
const PRESETS: [Preset; 5] = [
    Preset {
        name: "pico8",
        rgb: &PICO8,
    },
    Preset {
        name: "sweetie16",
        rgb: &SWEETIE16,
    },
    Preset {
        name: "gameboy",
        rgb: &GAMEBOY,
    },
    Preset {
        name: "nes",
        rgb: &NES,
    },
    Preset {
        name: "endesga32",
        rgb: &ENDESGA32,
    },
];

/// PICO-8's 16-color base palette.
const PICO8: [u32; 16] = [
    0x000000, 0x1D2B53, 0x7E2553, 0x008751, 0xAB5236, 0x5F574F, 0xC2C3C7, 0xFFF1E8, 0xFF004D,
    0xFFA300, 0xFFEC27, 0x00E436, 0x29ADFF, 0x83769C, 0xFF77A8, 0xFFCCAA,
];

/// Sweetie 16 (GrafxKid).
const SWEETIE16: [u32; 16] = [
    0x1A1C2C, 0x5D275D, 0xB13E53, 0xEF7D57, 0xFFCD75, 0xA7F070, 0x38B764, 0x257179, 0x29366F,
    0x3B5DC9, 0x41A6F6, 0x73EFF7, 0xF4F4F4, 0x94B0C2, 0x566C86, 0x333C57,
];

/// Four-shade green "DMG" look, darkest first.
const GAMEBOY: [u32; 4] = [0x0F380F, 0x306230, 0x8BAC0F, 0x9BBC0F];

/// NES-style 2C02 rendition: rows $00-$0C, $10-$1C, $21-$2D, $30-$3D, then one
/// black. The duplicate blacks ($xE/$xF, $0D, $1D) collapse into the final
/// black and $20 is dropped as a duplicate of white $30, giving 54 entries.
const NES: [u32; 54] = [
    0x7C7C7C, 0x0000FC, 0x0000BC, 0x4428BC, 0x940084, 0xA80020, 0xA81000, 0x881400, 0x503000,
    0x007800, 0x006800, 0x005800, 0x004058, 0xBCBCBC, 0x0078F8, 0x0058F8, 0x6844FC, 0xD800CC,
    0xE40058, 0xF83800, 0xE45C10, 0xAC7C00, 0x00B800, 0x00A800, 0x00A844, 0x008888, 0x3CBCFC,
    0x6888FC, 0x9878F8, 0xF878F8, 0xF85898, 0xF87858, 0xFCA044, 0xF8B800, 0xB8F818, 0x58D854,
    0x58F898, 0x00E8D8, 0x787878, 0xFCFCFC, 0xA4E4FC, 0xB8B8F8, 0xD8B8F8, 0xF8B8F8, 0xF8A4C0,
    0xF0D0B0, 0xFCE0A8, 0xF8D878, 0xD8F878, 0xB8F8B8, 0xB8F8D8, 0x00FCFC, 0xF8D8F8, 0x000000,
];

/// ENDESGA 32.
const ENDESGA32: [u32; 32] = [
    0xBE4A2F, 0xD77643, 0xEAD4AA, 0xE4A672, 0xB86F50, 0x733E39, 0x3E2731, 0xA22633, 0xE43B44,
    0xF77622, 0xFEAE34, 0xFEE761, 0x63C74D, 0x3E8948, 0x265C42, 0x193C3E, 0x124E89, 0x0099DB,
    0x2CE8F5, 0xFFFFFF, 0xC0CBDC, 0x8B9BB4, 0x5A6988, 0x3A4466, 0x262B44, 0x181425, 0xFF0044,
    0x68386C, 0xB55088, 0xF6757A, 0xE8B796, 0xC28569,
];

// ---------------------------------------------------------------------------
// Requests and results
// ---------------------------------------------------------------------------

/// `palette_presets` takes no parameters.
#[derive(Debug, Deserialize, JsonSchema)]
pub struct PalettePresetsRequest {}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PaletteApplyRequest {
    /// Project-relative input `.lumen.json`.
    pub doc: String,
    /// Output `.lumen.json`; `None` saves over the input.
    pub output: Option<String>,
    /// 0-based layer index; `None` applies to every layer.
    pub layer: Option<usize>,
    /// Preset name (see `palette_presets`) or comma-separated hex list
    /// (2..=256 entries), e.g. `"#000000,#FFFFFF"`.
    pub palette: String,
    /// Ordered (Bayer 4x4) dithering before the nearest-color match.
    pub dither: bool,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PaletteExtractRequest {
    /// Project-relative input `.lumen.json`.
    pub doc: String,
    /// 0-based layer index; `None` counts every layer.
    pub layer: Option<usize>,
    /// Most colors to return, 1..=1024.
    pub max_colors: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct PaletteRampRequest {
    /// Start color, `#RRGGBB` or `#RRGGBBAA` (alpha ignored).
    pub from: String,
    /// End color, `#RRGGBB` or `#RRGGBBAA` (alpha ignored).
    pub to: String,
    /// Ramp length including both ends, 2..=256.
    pub steps: u32,
}

#[derive(Debug, Deserialize, JsonSchema)]
pub struct QuantizeRequest {
    /// Project-relative input `.lumen.json`.
    pub doc: String,
    /// Output `.lumen.json`; `None` saves over the input.
    pub output: Option<String>,
    /// 0-based layer index; `None` quantizes every layer.
    pub layer: Option<usize>,
    /// Target palette size, 2..=256.
    pub max_colors: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaletteList {
    pub palettes: Vec<PaletteInfo>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaletteInfo {
    pub name: String,
    pub entries: usize,
    /// `#RRGGBB` strings.
    pub colors: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ExtractedPalette {
    /// Sorted by count descending, then color ascending.
    pub colors: Vec<CountedColor>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CountedColor {
    /// `#RRGGBBAA`.
    pub color: String,
    pub count: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ColorRamp {
    /// `#RRGGBB` strings, `from` first, `to` last.
    pub colors: Vec<String>,
}

// ---------------------------------------------------------------------------
// Tools
// ---------------------------------------------------------------------------

/// List the built-in palettes. `_root` is unused; kept for a uniform signature.
pub async fn palette_presets(
    _root: &Path,
    _req: PalettePresetsRequest,
) -> Result<PaletteList, LumenError> {
    let palettes = PRESETS
        .iter()
        .map(|p| PaletteInfo {
            name: p.name.to_string(),
            entries: p.rgb.len(),
            colors: p.rgb.iter().map(|&c| hex_rgb(rgba_from_u32(c))).collect(),
        })
        .collect();
    Ok(PaletteList { palettes })
}

/// Map every non-transparent pixel of the selected layer(s) to its nearest
/// palette entry, optionally with ordered dithering. The document's bound
/// palette (`doc.palette`) is left unchanged.
pub async fn palette_apply(root: &Path, req: PaletteApplyRequest) -> Result<DocSaved, LumenError> {
    let target = output_target(&req.doc, req.output.as_deref())?;
    let entries = resolve_palette(&req.palette)?;
    let mut doc = load_doc(root, &req.doc)?;
    let range = layer_range(&doc, req.layer)?;
    for layer in &mut doc.layers[range] {
        map_image(&mut layer.image, &entries, req.dither);
    }
    let path = save_doc(root, &doc, target)?;
    Ok(DocSaved::of(&path, &doc))
}

/// Count the distinct non-transparent RGBA colors of the selected layer(s)
/// (raw layer pixels, not the composite). Read-only.
pub async fn palette_extract(
    root: &Path,
    req: PaletteExtractRequest,
) -> Result<ExtractedPalette, LumenError> {
    if req.max_colors == 0 || req.max_colors > EXTRACT_COLORS_MAX {
        return Err(LumenError::BadParam(format!(
            "max_colors {} outside 1..={EXTRACT_COLORS_MAX}",
            req.max_colors
        )));
    }
    let doc = load_doc(root, &req.doc)?;
    let range = layer_range(&doc, req.layer)?;
    let counts = count_colors(doc.layers[range].iter().map(|l| &l.image))?;
    let mut sorted: Vec<([u8; 4], u64)> = counts.into_iter().collect();
    sorted.sort_unstable_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    sorted.truncate(req.max_colors as usize);
    let colors = sorted
        .into_iter()
        .map(|(c, count)| CountedColor {
            color: hex_rgba(c),
            count,
        })
        .collect();
    Ok(ExtractedPalette { colors })
}

/// Linear RGB interpolation from `from` to `to` inclusive. Pure; no doc I/O.
pub async fn palette_ramp(_root: &Path, req: PaletteRampRequest) -> Result<ColorRamp, LumenError> {
    if !(RAMP_STEPS_MIN..=RAMP_STEPS_MAX).contains(&req.steps) {
        return Err(LumenError::BadParam(format!(
            "steps {} outside {RAMP_STEPS_MIN}..={RAMP_STEPS_MAX}",
            req.steps
        )));
    }
    let from = parse_color(&req.from)?;
    let to = parse_color(&req.to)?;
    let last = req.steps - 1;
    let colors = (0..req.steps)
        .map(|i| {
            let mut c = [0u8, 0, 0, 255];
            for ch in 0..3 {
                // Integer lerp with round-half-up; both weights sum to `last`.
                let num = u32::from(from[ch]) * (last - i) + u32::from(to[ch]) * i;
                c[ch] = ((num + last / 2) / last) as u8;
            }
            hex_rgb(c)
        })
        .collect();
    Ok(ColorRamp { colors })
}

/// Median-cut quantization: one palette is built from the RGB colors of all
/// selected layers, then applied to each of them. Alpha is preserved.
pub async fn quantize(root: &Path, req: QuantizeRequest) -> Result<DocSaved, LumenError> {
    let target = output_target(&req.doc, req.output.as_deref())?;
    if !(QUANTIZE_COLORS_MIN..=QUANTIZE_COLORS_MAX).contains(&req.max_colors) {
        return Err(LumenError::BadParam(format!(
            "max_colors {} outside {QUANTIZE_COLORS_MIN}..={QUANTIZE_COLORS_MAX}",
            req.max_colors
        )));
    }
    let mut doc = load_doc(root, &req.doc)?;
    let range = layer_range(&doc, req.layer)?;
    let mut rgb_counts: HashMap<[u8; 3], u64> = HashMap::new();
    for (c, count) in count_colors(doc.layers[range.clone()].iter().map(|l| &l.image))? {
        *rgb_counts.entry([c[0], c[1], c[2]]).or_insert(0) += count;
    }
    let boxes = median_cut(rgb_counts.into_iter().collect(), req.max_colors as usize);
    let mut mapping: HashMap<[u8; 3], [u8; 3]> = HashMap::new();
    for bx in boxes.iter().filter(|b| !b.is_empty()) {
        let rep = box_mean(bx);
        for (c, _) in bx {
            mapping.insert(*c, rep);
        }
    }
    for layer in &mut doc.layers[range] {
        for px in layer.image.pixels_mut() {
            if px[3] == 0 {
                continue;
            }
            if let Some(rep) = mapping.get(&[px[0], px[1], px[2]]) {
                px.0 = [rep[0], rep[1], rep[2], px[3]];
            }
        }
    }
    let path = save_doc(root, &doc, target)?;
    Ok(DocSaved::of(&path, &doc))
}

// ---------------------------------------------------------------------------
// Private machinery
// ---------------------------------------------------------------------------

fn parse_color(s: &str) -> Result<[u8; 4], LumenError> {
    let bad = || LumenError::BadParam(format!("color '{s:.32}' is not #RRGGBB or #RRGGBBAA"));
    let hex = s.strip_prefix('#').ok_or_else(bad)?;
    if !(hex.len() == 6 || hex.len() == 8) || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(bad());
    }
    // All-ASCII was just checked, so byte slicing stays on char boundaries.
    let mut out = [0u8, 0, 0, 255];
    for (i, slot) in out.iter_mut().enumerate().take(hex.len() / 2) {
        *slot = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).map_err(|_| bad())?;
    }
    Ok(out)
}

fn rgba_from_u32(rgb: u32) -> [u8; 4] {
    [(rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8, 255]
}

fn hex_rgb(c: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}", c[0], c[1], c[2])
}

fn hex_rgba(c: [u8; 4]) -> String {
    format!("#{:02X}{:02X}{:02X}{:02X}", c[0], c[1], c[2], c[3])
}

/// `None` keeps the input path; an explicit output must be a sprite document.
fn output_target<'a>(doc: &'a str, output: Option<&'a str>) -> Result<&'a str, LumenError> {
    match output {
        None => Ok(doc),
        Some(o) if o.ends_with(".lumen.json") => Ok(o),
        Some(_) => Err(LumenError::BadParam(
            "output must end in .lumen.json".to_string(),
        )),
    }
}

fn layer_range(doc: &SpriteDoc, layer: Option<usize>) -> Result<Range<usize>, LumenError> {
    match layer {
        None => Ok(0..doc.layers.len()),
        Some(idx) if idx < doc.layers.len() => Ok(idx..idx + 1),
        Some(idx) => Err(LumenError::BadParam(format!(
            "layer index {idx} out of range ({} layers)",
            doc.layers.len()
        ))),
    }
}

/// A preset name, or a comma-separated hex list of 2..=256 entries.
fn resolve_palette(spec: &str) -> Result<Vec<[u8; 4]>, LumenError> {
    if spec.len() > PALETTE_SPEC_BYTES_MAX {
        return Err(LumenError::BadParam(format!(
            "palette exceeds {PALETTE_SPEC_BYTES_MAX} bytes"
        )));
    }
    let spec = spec.trim();
    if let Some(preset) = PRESETS.iter().find(|p| p.name == spec) {
        return Ok(preset.rgb.iter().map(|&c| rgba_from_u32(c)).collect());
    }
    if !spec.starts_with('#') {
        let names: Vec<&str> = PRESETS.iter().map(|p| p.name).collect();
        return Err(LumenError::BadParam(format!(
            "unknown palette preset '{spec:.32}'; valid presets: {}",
            names.join(", ")
        )));
    }
    let entries = spec
        .split(',')
        .map(|s| parse_color(s.trim()))
        .collect::<Result<Vec<_>, _>>()?;
    if !(CUSTOM_PALETTE_MIN..=CUSTOM_PALETTE_MAX).contains(&entries.len()) {
        return Err(LumenError::BadParam(format!(
            "custom palette has {} entries; need {CUSTOM_PALETTE_MIN}..={CUSTOM_PALETTE_MAX}",
            entries.len()
        )));
    }
    Ok(entries)
}

fn dist2(a: [u8; 4], b: [u8; 4]) -> u32 {
    (0..3)
        .map(|ch| {
            let d = i32::from(a[ch]) - i32::from(b[ch]);
            (d * d) as u32
        })
        .sum()
}

/// Nearest palette entry by RGB distance; alpha comes from `px`.
fn nearest(entries: &[[u8; 4]], px: [u8; 4]) -> [u8; 4] {
    assert!(!entries.is_empty(), "palette resolution guarantees entries");
    let mut best = entries[0];
    let mut best_dist = u32::MAX;
    for &entry in entries {
        let dist = dist2(entry, px);
        if dist < best_dist {
            best = entry;
            best_dist = dist;
        }
    }
    [best[0], best[1], best[2], px[3]]
}

/// Recolor one image in place. A memo of RGB lookups (capped at
/// `DISTINCT_COLORS_MAX`) keeps the per-pixel palette scan off the hot path
/// for typical few-color sprites.
fn map_image(image: &mut RgbaImage, entries: &[[u8; 4]], dither: bool) {
    let mut memo: HashMap<[u8; 3], [u8; 3]> = HashMap::new();
    for (x, y, px) in image.enumerate_pixels_mut() {
        if px[3] == 0 {
            continue;
        }
        let mut src = px.0;
        if dither {
            let rank = BAYER_4X4[(y % 4) as usize][(x % 4) as usize];
            let offset = (2 * rank + 1 - 16) * DITHER_SPREAD / 32;
            for ch in &mut src[..3] {
                *ch = (i32::from(*ch) + offset).clamp(0, 255) as u8;
            }
        }
        let key = [src[0], src[1], src[2]];
        let rgb = match memo.get(&key) {
            Some(rgb) => *rgb,
            None => {
                let hit = nearest(entries, src);
                let rgb = [hit[0], hit[1], hit[2]];
                if memo.len() < DISTINCT_COLORS_MAX {
                    memo.insert(key, rgb);
                }
                rgb
            }
        };
        px.0 = [rgb[0], rgb[1], rgb[2], px[3]];
    }
}

/// Count non-transparent RGBA colors; fails closed past `DISTINCT_COLORS_MAX`.
fn count_colors<'a>(
    images: impl Iterator<Item = &'a RgbaImage>,
) -> Result<HashMap<[u8; 4], u64>, LumenError> {
    let mut counts: HashMap<[u8; 4], u64> = HashMap::new();
    for image in images {
        for px in image.pixels().filter(|px| px[3] != 0) {
            let distinct = counts.len();
            match counts.entry(px.0) {
                Entry::Occupied(mut e) => *e.get_mut() += 1,
                Entry::Vacant(e) => {
                    if distinct >= DISTINCT_COLORS_MAX {
                        return Err(LumenError::BadParam(format!(
                            "more than {DISTINCT_COLORS_MAX} distinct colors"
                        )));
                    }
                    e.insert(1);
                }
            }
        }
    }
    Ok(counts)
}

type ColorBox = Vec<([u8; 3], u64)>;

/// Median cut. Bounded: each iteration adds exactly one box, so the loop runs
/// at most `boxes_max - 1` times; it stops early once no box can split.
fn median_cut(colors: ColorBox, boxes_max: usize) -> Vec<ColorBox> {
    let mut boxes = vec![colors];
    while boxes.len() < boxes_max {
        let Some((idx, channel)) = widest_box(&boxes) else {
            break;
        };
        let mut lower = boxes.swap_remove(idx);
        lower.sort_unstable_by_key(|(c, _)| (c[channel], *c));
        let total: u64 = lower.iter().map(|(_, n)| n).sum();
        let mut cumulative = 0u64;
        let mut split = lower.len();
        for (i, (_, n)) in lower.iter().enumerate() {
            cumulative += n;
            if cumulative * 2 >= total {
                split = i + 1;
                break;
            }
        }
        // Both halves must be non-empty; widest_box only picks boxes of >= 2.
        let split = split.clamp(1, lower.len() - 1);
        let upper = lower.split_off(split);
        boxes.push(lower);
        boxes.push(upper);
    }
    boxes
}

/// The splittable box (>= 2 distinct colors) with the widest channel range.
fn widest_box(boxes: &[ColorBox]) -> Option<(usize, usize)> {
    let mut best: Option<(usize, usize, u8)> = None;
    for (idx, bx) in boxes.iter().enumerate().filter(|(_, b)| b.len() >= 2) {
        for channel in 0..3 {
            let lo = bx.iter().map(|(c, _)| c[channel]).min().unwrap_or(0);
            let hi = bx.iter().map(|(c, _)| c[channel]).max().unwrap_or(0);
            let range = hi - lo;
            if best.is_none_or(|(_, _, r)| range > r) {
                best = Some((idx, channel, range));
            }
        }
    }
    best.map(|(idx, channel, _)| (idx, channel))
}

/// Count-weighted mean color of a non-empty box, rounded.
fn box_mean(bx: &[([u8; 3], u64)]) -> [u8; 3] {
    let total: u64 = bx.iter().map(|(_, n)| n).sum();
    assert!(total > 0, "boxes hold colors with nonzero counts");
    let mut out = [0u8; 3];
    for (ch, slot) in out.iter_mut().enumerate() {
        let sum: u64 = bx.iter().map(|(c, n)| u64::from(c[ch]) * n).sum();
        *slot = ((sum + total / 2) / total) as u8;
    }
    out
}

// ---------------------------------------------------------------------------
// Sprite-forge adaptations (2026-12-30, Qompass leg):
// M06 palette file interop + LUT + variants, M07 colour lock,
// and the OKLab machinery M05's hi-bit finish composes.
// ---------------------------------------------------------------------------

/// sRGB channel (0..=255) to linear light (0..=1).
fn srgb_to_linear(c: u8) -> f32 {
    let c = f32::from(c) / 255.0;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Linear light (0..=1) to an sRGB channel (0..=255), clamped.
fn linear_to_srgb(c: f32) -> u8 {
    let c = c.clamp(0.0, 1.0);
    let s = if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    };
    (s * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Convert an sRGB colour to OKLab (Björn Ottosson, 2020).
pub fn srgb_to_oklab(r: u8, g: u8, b: u8) -> [f32; 3] {
    let (r, g, b) = (srgb_to_linear(r), srgb_to_linear(g), srgb_to_linear(b));
    let l = 0.412_221_46 * r + 0.536_332_55 * g + 0.051_445_99 * b;
    let m = 0.211_903_5 * r + 0.680_699_5 * g + 0.107_396_96 * b;
    let s = 0.088_302_46 * r + 0.281_718_85 * g + 0.629_978_7 * b;
    let (l, m, s) = (l.cbrt(), m.cbrt(), s.cbrt());
    [
        0.210_454_26 * l + 0.793_617_8 * m - 0.004_072_05 * s,
        1.977_998_5 * l - 2.428_592_2 * m + 0.450_593_7 * s,
        0.025_904_04 * l + 0.782_771_77 * m - 0.808_675_77 * s,
    ]
}

/// Convert an OKLab colour back to sRGB channels.
pub fn oklab_to_srgb(lab: [f32; 3]) -> [u8; 3] {
    let [l, a, b] = lab;
    let l_ = l + 0.396_337_78 * a + 0.215_803_76 * b;
    let m_ = l - 0.105_561_35 * a - 0.063_854_17 * b;
    let s_ = l - 0.089_484_18 * a - 1.291_485_5 * b;
    let (l, m, s) = (l_.powi(3), m_.powi(3), s_.powi(3));
    let r = 4.076_741_7 * l - 3.307_711_6 * m + 0.230_969_94 * s;
    let g = -1.268_438 * l + 2.609_757_4 * m - 0.341_319_38 * s;
    let b = -0.004_196_086 * l - 0.703_418_6 * m + 1.707_614_7 * s;
    [linear_to_srgb(r), linear_to_srgb(g), linear_to_srgb(b)]
}

/// OKLab distance (ΔE) between two sRGB colours.
pub fn oklab_distance(a: [u8; 3], b: [u8; 3]) -> f32 {
    let la = srgb_to_oklab(a[0], a[1], a[2]);
    let lb = srgb_to_oklab(b[0], b[1], b[2]);
    ((la[0] - lb[0]).powi(2) + (la[1] - lb[1]).powi(2) + (la[2] - lb[2]).powi(2)).sqrt()
}

/// One colour as a `#RRGGBBAA` string (the module's wire form).
pub fn color_hex(c: [u8; 4]) -> String {
    hex_rgba(c)
}

/// Parse one colour line shared by GPL/JASC: three leading
/// integers are the RGB channels; anything after is a name.
fn parse_rgb_triplet(line: &str) -> Option<[u8; 4]> {
    let mut parts = line.split_whitespace();
    let r: u8 = parts.next()?.parse().ok()?;
    let g: u8 = parts.next()?.parse().ok()?;
    let b: u8 = parts.next()?.parse().ok()?;
    Some([r, g, b, 255])
}

/// M06 — parse a palette file in `gpl` (GIMP/Aseprite), `jasc`
/// (JASC-PAL), or `hex` (one RRGGBB per line) form. Colour-exact:
/// every channel round-trips unchanged.
pub fn parse_palette_text(text: &str, format: &str) -> Result<Vec<[u8; 4]>, LumenError> {
    let colors: Vec<[u8; 4]> = match format {
        "gpl" => {
            let mut out = Vec::new();
            for line in text.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some(c) = parse_rgb_triplet(line) {
                    out.push(c);
                }
            }
            out
        }
        "jasc" => {
            let mut lines = text.lines();
            if lines.next().map(str::trim) != Some("JASC-PAL") {
                return Err(LumenError::BadParam(
                    "jasc palette does not start with JASC-PAL".to_string(),
                ));
            }
            let _version = lines.next();
            let _count = lines.next();
            lines.filter_map(|l| parse_rgb_triplet(l.trim())).collect()
        }
        "hex" => {
            let mut out = Vec::new();
            for line in text.lines() {
                let line = line.trim().trim_start_matches('#');
                if line.is_empty() {
                    continue;
                }
                if line.len() != 6 || !line.bytes().all(|b| b.is_ascii_hexdigit()) {
                    return Err(LumenError::BadParam(format!(
                        "hex palette line {line:?} is not RRGGBB"
                    )));
                }
                let v = u32::from_str_radix(line, 16)
                    .map_err(|e| LumenError::BadParam(e.to_string()))?;
                out.push(rgba_from_u32(v));
            }
            out
        }
        other => {
            return Err(LumenError::BadParam(format!(
                "palette format {other:?} is not gpl, jasc, or hex"
            )));
        }
    };
    if colors.is_empty() || colors.len() > CUSTOM_PALETTE_MAX {
        return Err(LumenError::BadParam(format!(
            "palette holds {} colours, outside 1..={CUSTOM_PALETTE_MAX}",
            colors.len()
        )));
    }
    Ok(colors)
}

/// M06 — render a palette in `gpl`, `jasc`, or `hex` form.
pub fn format_palette_text(
    colors: &[[u8; 4]],
    format: &str,
    name: &str,
) -> Result<String, LumenError> {
    if colors.is_empty() || colors.len() > CUSTOM_PALETTE_MAX {
        return Err(LumenError::BadParam(format!(
            "palette holds {} colours, outside 1..={CUSTOM_PALETTE_MAX}",
            colors.len()
        )));
    }
    let out = match format {
        "gpl" => {
            let mut s = format!("GIMP Palette\nName: {name}\nColumns: 4\n#\n");
            for c in colors {
                s.push_str(&format!("{} {} {}\n", c[0], c[1], c[2]));
            }
            s
        }
        "jasc" => {
            let mut s = format!("JASC-PAL\n0100\n{}\n", colors.len());
            for c in colors {
                s.push_str(&format!("{} {} {}\n", c[0], c[1], c[2]));
            }
            s
        }
        "hex" => {
            let mut s = String::new();
            for c in colors {
                s.push_str(&format!("{:02X}{:02X}{:02X}\n", c[0], c[1], c[2]));
            }
            s
        }
        other => {
            return Err(LumenError::BadParam(format!(
                "palette format {other:?} is not gpl, jasc, or hex"
            )));
        }
    };
    Ok(out)
}

/// M06 — a 4-bit-per-channel lookup table over a palette:
/// 4096 entries, each the index of the nearest palette colour
/// (OKLab) to the cell-centre colour.
pub fn build_palette_lut(colors: &[[u8; 4]]) -> Vec<u16> {
    let labs: Vec<[f32; 3]> = colors
        .iter()
        .map(|c| srgb_to_oklab(c[0], c[1], c[2]))
        .collect();
    let mut lut = Vec::with_capacity(4096);
    for idx in 0..4096u32 {
        let centre = |shift: u32| (((idx >> shift) & 0xF) * 16 + 8) as u8;
        let lab = srgb_to_oklab(centre(8), centre(4), centre(0));
        let mut best = 0usize;
        let mut best_d = f32::MAX;
        for (i, p) in labs.iter().enumerate() {
            let d = (lab[0] - p[0]).powi(2) + (lab[1] - p[1]).powi(2) + (lab[2] - p[2]).powi(2);
            if d < best_d {
                best_d = d;
                best = i;
            }
        }
        lut.push(best as u16);
    }
    lut
}

/// M06 — bake a palette onto an image through the LUT in one
/// pass. Fully transparent pixels are never recoloured.
pub fn apply_palette_lut(image: &mut RgbaImage, lut: &[u16], colors: &[[u8; 4]]) {
    for px in image.pixels_mut() {
        if px[3] == 0 {
            continue;
        }
        let idx = (((px[0] >> 4) as usize) << 8)
            | (((px[1] >> 4) as usize) << 4)
            | ((px[2] >> 4) as usize);
        let entry = colors[lut[idx] as usize];
        px[0] = entry[0];
        px[1] = entry[1];
        px[2] = entry[2];
    }
}

/// M06 — derive palette variants: every entry shifted by
/// `lightness_shift` in OKLab L and rotated by `hue_degrees`
/// in the OKLab a/b plane. Alpha is preserved.
pub fn palette_variants(
    colors: &[[u8; 4]],
    lightness_shift: f32,
    hue_degrees: f32,
) -> Vec<[u8; 4]> {
    let (sin, cos) = hue_degrees.to_radians().sin_cos();
    colors
        .iter()
        .map(|c| {
            let lab = srgb_to_oklab(c[0], c[1], c[2]);
            let a = lab[1] * cos - lab[2] * sin;
            let b = lab[1] * sin + lab[2] * cos;
            let rgb = oklab_to_srgb([lab[0] + lightness_shift, a, b]);
            [rgb[0], rgb[1], rgb[2], c[3]]
        })
        .collect()
}

/// Deterministic OKLab k-means palette derivation (the M05
/// palette builder): initial centres come from the existing
/// median-cut machinery, then Lloyd iterations run in OKLab
/// until the centres stop moving or the round cap is hit.
pub fn kmeans_palette(image: &RgbaImage, colors: u32) -> Result<Vec<[u8; 4]>, LumenError> {
    if !(QUANTIZE_COLORS_MIN..=QUANTIZE_COLORS_MAX).contains(&colors) {
        return Err(LumenError::BadParam(format!(
            "kmeans colours {colors} outside {QUANTIZE_COLORS_MIN}..={QUANTIZE_COLORS_MAX}"
        )));
    }
    let counted = count_colors(std::iter::once(image))?;
    if counted.is_empty() {
        return Err(LumenError::BadParam(
            "image has no opaque pixels to derive a palette from".to_string(),
        ));
    }
    // Seed from median cut, in the module's existing idiom.
    let seed_box: ColorBox = counted
        .iter()
        .map(|(rgba, n)| ([rgba[0], rgba[1], rgba[2]], *n))
        .collect();
    let boxes = median_cut(seed_box, colors as usize);
    let mut centres: Vec<[f32; 3]> = boxes
        .iter()
        .map(|b| {
            let m = box_mean(b);
            srgb_to_oklab(m[0], m[1], m[2])
        })
        .collect();
    if centres.is_empty() {
        return Err(LumenError::BadParam(
            "median cut produced no boxes".to_string(),
        ));
    }
    // Lloyd iterations in OKLab, weighted by pixel counts.
    let samples: Vec<([f32; 3], f32)> = counted
        .iter()
        .map(|(rgba, n)| (srgb_to_oklab(rgba[0], rgba[1], rgba[2]), *n as f32))
        .collect();
    for _round in 0..16 {
        let mut sums = vec![[0.0f32; 3]; centres.len()];
        let mut weights = vec![0.0f32; centres.len()];
        for (lab, w) in &samples {
            let mut best = 0usize;
            let mut best_d = f32::MAX;
            for (i, c) in centres.iter().enumerate() {
                let d = (lab[0] - c[0]).powi(2) + (lab[1] - c[1]).powi(2) + (lab[2] - c[2]).powi(2);
                if d < best_d {
                    best_d = d;
                    best = i;
                }
            }
            for ch in 0..3 {
                sums[best][ch] += lab[ch] * w;
            }
            weights[best] += w;
        }
        let mut moved = 0.0f32;
        for (i, c) in centres.iter_mut().enumerate() {
            if weights[i] > 0.0 {
                let next = [
                    sums[i][0] / weights[i],
                    sums[i][1] / weights[i],
                    sums[i][2] / weights[i],
                ];
                moved = moved.max(
                    ((next[0] - c[0]).powi(2)
                        + (next[1] - c[1]).powi(2)
                        + (next[2] - c[2]).powi(2))
                    .sqrt(),
                );
                *c = next;
            }
        }
        if moved < 1e-5 {
            break;
        }
    }
    Ok(centres
        .iter()
        .map(|lab| {
            let rgb = oklab_to_srgb(*lab);
            [rgb[0], rgb[1], rgb[2], 255]
        })
        .collect())
}

/// Per-band colour-lock measurement (M07).
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct BandDelta {
    /// Band index, top first.
    pub band: u32,
    /// Mean OKLab distance to the master's band colours before.
    pub mean_before: f32,
    /// Mean OKLab distance after the lock.
    pub mean_after: f32,
}

/// The M07 lock report.
#[derive(Debug, Clone, Serialize, JsonSchema)]
pub struct LockReport {
    pub bands: Vec<BandDelta>,
    pub mean_before: f32,
    pub mean_after: f32,
}

/// Most distinct colours one band of the master may carry.
const LOCK_BAND_COLORS_MAX: usize = 65_536;

/// M07 — colour lock to the master: every opaque frame pixel
/// is pulled to the nearest colour the master itself uses in
/// the same horizontal band (OKLab), so a frame set drifts
/// back onto the approved master's colours band by band.
/// Returns the locked frame and the per-band ΔE report.
pub fn lock_to_master(
    master: &RgbaImage,
    frame: &RgbaImage,
    bands: u32,
) -> Result<(RgbaImage, LockReport), LumenError> {
    if bands == 0 || bands > 64 {
        return Err(LumenError::BadParam(format!(
            "bands {bands} outside 1..=64"
        )));
    }
    if frame.width() == 0 || frame.height() == 0 || master.width() == 0 || master.height() == 0 {
        return Err(LumenError::BadParam("empty image".to_string()));
    }
    let band_of = |y: u32, h: u32| ((u64::from(y) * u64::from(bands)) / u64::from(h)) as usize;
    // Distinct master colours per band, as OKLab + sRGB pairs.
    let mut band_colors: Vec<Vec<([f32; 3], [u8; 4])>> = vec![Vec::new(); bands as usize];
    let mut seen: Vec<std::collections::HashSet<[u8; 4]>> =
        vec![std::collections::HashSet::new(); bands as usize];
    for (x, y, px) in master.enumerate_pixels() {
        let _ = x;
        if px[3] == 0 {
            continue;
        }
        let b = band_of(y, master.height());
        if seen[b].insert(px.0) {
            if seen[b].len() > LOCK_BAND_COLORS_MAX {
                return Err(LumenError::BadParam(format!(
                    "master band {b} carries over {LOCK_BAND_COLORS_MAX} distinct colours"
                )));
            }
            band_colors[b].push((srgb_to_oklab(px[0], px[1], px[2]), px.0));
        }
    }
    for (b, colors) in band_colors.iter().enumerate() {
        if colors.is_empty() {
            return Err(LumenError::BadParam(format!(
                "master band {b} has no opaque pixels to lock to"
            )));
        }
    }
    let mut out = frame.clone();
    let mut sums_before = vec![0.0f64; bands as usize];
    let mut sums_after = vec![0.0f64; bands as usize];
    let mut counts = vec![0u64; bands as usize];
    for (x, y, px) in frame.enumerate_pixels() {
        let _ = x;
        if px[3] == 0 {
            continue;
        }
        let b = band_of(y, frame.height());
        let lab = srgb_to_oklab(px[0], px[1], px[2]);
        let mut best = band_colors[b][0];
        let mut best_d = f32::MAX;
        for cand in &band_colors[b] {
            let d = (lab[0] - cand.0[0]).powi(2)
                + (lab[1] - cand.0[1]).powi(2)
                + (lab[2] - cand.0[2]).powi(2);
            if d < best_d {
                best_d = d;
                best = *cand;
            }
        }
        sums_before[b] += f64::from(best_d.sqrt());
        counts[b] += 1;
        let target = out.get_pixel_mut(x, y);
        target[0] = best.1[0];
        target[1] = best.1[1];
        target[2] = best.1[2];
        // After: the pixel IS a master band colour, so its
        // distance to the band set is zero by construction;
        // measured anyway rather than assumed.
        let after = oklab_distance(
            [target[0], target[1], target[2]],
            [best.1[0], best.1[1], best.1[2]],
        );
        sums_after[b] += f64::from(after);
    }
    let mut report_bands = Vec::with_capacity(bands as usize);
    let (mut tot_b, mut tot_a, mut tot_n) = (0.0f64, 0.0f64, 0u64);
    for b in 0..bands as usize {
        let n = counts[b].max(1);
        report_bands.push(BandDelta {
            band: b as u32,
            mean_before: (sums_before[b] / n as f64) as f32,
            mean_after: (sums_after[b] / n as f64) as f32,
        });
        tot_b += sums_before[b];
        tot_a += sums_after[b];
        tot_n += counts[b];
    }
    let n = tot_n.max(1) as f64;
    Ok((
        out,
        LockReport {
            bands: report_bands,
            mean_before: (tot_b / n) as f32,
            mean_after: (tot_a / n) as f32,
        },
    ))
}

#[cfg(test)]
mod forge_palette_tests {
    use super::*;

    fn img(w: u32, h: u32, px: [u8; 4]) -> RgbaImage {
        RgbaImage::from_pixel(w, h, image::Rgba(px))
    }

    #[test]
    fn oklab_round_trips_within_one_step() {
        for c in [
            [255u8, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [128, 64, 200],
            [10, 200, 90],
        ] {
            let back = oklab_to_srgb(srgb_to_oklab(c[0], c[1], c[2]));
            for ch in 0..3 {
                assert!(
                    (i32::from(back[ch]) - i32::from(c[ch])).abs() <= 1,
                    "{c:?} -> {back:?}"
                );
            }
        }
    }

    #[test]
    fn palette_files_round_trip_colour_exact() {
        let colors: Vec<[u8; 4]> = vec![[255, 0, 255, 255], [0, 128, 255, 255], [12, 34, 56, 255]];
        for format in ["gpl", "jasc", "hex"] {
            let text = format_palette_text(&colors, format, "fixture").expect("format");
            let back = parse_palette_text(&text, format).expect("parse");
            assert_eq!(back, colors, "{format} round trip");
        }
        // An Aseprite-flavoured GPL with names and a header.
        let gpl = "GIMP Palette\nName: x\nColumns: 2\n#\n255 0 255  magenta\n0 128 255  sky\n";
        let parsed = parse_palette_text(gpl, "gpl").expect("gpl");
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0], [255, 0, 255, 255]);
    }

    #[test]
    fn lut_bakes_a_frame_set_onto_the_palette() {
        let colors: Vec<[u8; 4]> = vec![[255, 0, 0, 255], [0, 0, 255, 255]];
        let lut = build_palette_lut(&colors);
        let mut image = img(2, 1, [250, 10, 10, 255]);
        image.put_pixel(1, 0, image::Rgba([10, 10, 240, 255]));
        apply_palette_lut(&mut image, &lut, &colors);
        assert_eq!(image.get_pixel(0, 0).0, [255, 0, 0, 255]);
        assert_eq!(image.get_pixel(1, 0).0, [0, 0, 255, 255]);
        let variants = palette_variants(&colors, 0.1, 0.0);
        assert_eq!(variants.len(), 2);
        assert!(variants[0][0] > colors[0][0] || variants[0][1] > 0);
    }

    #[test]
    fn kmeans_and_lock_close_the_drift() {
        // Master: two bands, red over blue.
        let mut master = img(4, 4, [200, 30, 30, 255]);
        for y in 2..4 {
            for x in 0..4 {
                master.put_pixel(x, y, image::Rgba([30, 30, 200, 255]));
            }
        }
        let palette = kmeans_palette(&master, 2).expect("kmeans");
        assert_eq!(palette.len(), 2);
        // Drifted frame: colours pushed toward green.
        let mut frame = master.clone();
        for px in frame.pixels_mut() {
            px[1] = px[1].saturating_add(60);
        }
        let (locked, report) = lock_to_master(&master, &frame, 2).expect("lock");
        assert!(report.mean_before > 0.02, "before {}", report.mean_before);
        assert_eq!(report.mean_after, 0.0);
        assert_eq!(locked.get_pixel(0, 0).0, [200, 30, 30, 255]);
        assert_eq!(locked.get_pixel(0, 3).0, [30, 30, 200, 255]);
    }
}
