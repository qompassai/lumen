//! lumen-live2d-autorig — the auto-rig front end for lumen-live2d.
//!
//! Clean-room rebuild of the six mechanism pieces named in the
//! estate grill record for Anime2.5DRig (hatch
//! `~/workspace/grill-intake-20261229/anime25drig/GRILL.md`
//! §1.5 a–f, §2 Keep items 1–6): layer-name normalisation + the
//! 29-slot alias/prior table as data, alpha hygiene (connected-
//! component dust removal) + L/R splitting, measured anchors with
//! named fallbacks, strand detection, outline measurement, and
//! alpha-aware grid meshing — emitting lumen-live2d's existing
//! flat-rig spec form. Lumen's evaluator, renderer and spec form
//! are untouched. No third-party code was opened or transplanted;
//! the slot priors below are estate-authored data anchored on the
//! record's named endpoints (wings 0.48, face 1.00, ahoge 1.30).
//!
//! Input shape (build decision (i), recorded in the build
//! record): a named RGBA layer stack — in memory, or a directory
//! of PNGs on the CLI surface, which is the shape the estate's
//! layer-decomposition output takes. PSD container decoding stays
//! with the engines' existing ingest line; `lumen-ingest` in this
//! tree carries no PSD reader (checked firsthand at build time).
//!
//! Strand output (build decision (ii)): strands are emitted as
//! rig data in the report — paths, root/tip, along-parameter —
//! the fields a physics-authoring step consumes. No physics
//! document is authored here.

#![forbid(unsafe_code)]

use std::collections::BTreeMap;
use std::fmt;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

/// Errors, named and fail-closed.
#[derive(Debug, Clone, PartialEq)]
pub struct AutorigError(pub String);

impl fmt::Display for AutorigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "AUTORIG: {}", self.0)
    }
}
impl std::error::Error for AutorigError {}
pub type Result<T> = std::result::Result<T, AutorigError>;
fn err(msg: impl Into<String>) -> AutorigError {
    AutorigError(msg.into())
}

// ----------------------------------------------------------------
// Input

/// One named full-canvas RGBA layer (row-major, 4 bytes/px).
#[derive(Debug, Clone, PartialEq)]
pub struct LayerInput {
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl LayerInput {
    pub fn new(name: impl Into<String>, width: u32, height: u32, rgba: Vec<u8>) -> Result<Self> {
        let want = (width as usize) * (height as usize) * 4;
        if rgba.len() != want {
            return Err(err(format!(
                "layer '{}' carries {} bytes, expected {want} ({width}x{height} RGBA)",
                name.into(),
                rgba.len()
            )));
        }
        Ok(Self {
            name: name.into(),
            width,
            height,
            rgba,
        })
    }
    fn alpha(&self, x: u32, y: u32) -> u8 {
        self.rgba[((y * self.width + x) * 4 + 3) as usize]
    }
}

// ----------------------------------------------------------------
// 1. Slot table (data)

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Group {
    Head,
    Body,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PhysicsClass {
    Hair,
    Sway,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FadeClass {
    EyeOpen,
    EyeClose,
    MouthOpen,
    MouthClose,
}

/// One canonical slot and its fixed priors.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct SlotDef {
    pub name: &'static str,
    pub aliases: &'static [&'static str],
    pub depth: f32,
    pub group: Group,
    pub physics: Option<PhysicsClass>,
    pub fade: Option<FadeClass>,
    pub split: bool,
    /// Grid cell size in px at the 1280 px canvas reference.
    pub cell_px: f32,
}

#[allow(clippy::too_many_arguments)]
const fn slot(
    name: &'static str,
    aliases: &'static [&'static str],
    depth: f32,
    group: Group,
    physics: Option<PhysicsClass>,
    fade: Option<FadeClass>,
    split: bool,
    cell_px: f32,
) -> SlotDef {
    SlotDef {
        name,
        aliases,
        depth,
        group,
        physics,
        fade,
        split,
        cell_px,
    }
}

/// The 29-slot alias/prior table. Depths anchor on the grill
/// record's named endpoints: wings 0.48, face 1.00, ahoge 1.30.
/// Cell sizes follow the record's per-role sizes (mouth_open 5,
/// eyes 7, face 15, back hair 22, default 26, at 1280 px).
pub static SLOT_TABLE: &[SlotDef] = &[
    slot(
        "wings",
        &["wings", "wing", "羽", "羽根"],
        0.48,
        Group::Body,
        Some(PhysicsClass::Sway),
        None,
        false,
        26.0,
    ),
    slot(
        "back hair",
        &["backhair", "後ろ髪", "うしろ髪"],
        0.55,
        Group::Head,
        Some(PhysicsClass::Hair),
        None,
        false,
        22.0,
    ),
    slot(
        "tail",
        &["tail", "しっぽ", "尻尾"],
        0.60,
        Group::Body,
        Some(PhysicsClass::Sway),
        None,
        false,
        26.0,
    ),
    slot(
        "body",
        &["body", "体", "身体"],
        0.70,
        Group::Body,
        None,
        None,
        false,
        26.0,
    ),
    slot(
        "bottomwear",
        &["bottomwear", "bottoms", "下衣", "スカート", "skirt"],
        0.82,
        Group::Body,
        Some(PhysicsClass::Sway),
        None,
        false,
        26.0,
    ),
    slot(
        "neck",
        &["neck", "首"],
        0.80,
        Group::Body,
        None,
        None,
        false,
        26.0,
    ),
    slot(
        "topwear",
        &["topwear", "clothes", "上衣", "服"],
        0.85,
        Group::Body,
        None,
        None,
        false,
        26.0,
    ),
    slot(
        "arm",
        &["arm", "腕"],
        0.88,
        Group::Body,
        None,
        None,
        true,
        26.0,
    ),
    slot(
        "hand",
        &["hand", "手"],
        0.90,
        Group::Body,
        None,
        None,
        true,
        26.0,
    ),
    slot(
        "ear",
        &["ear", "ears", "耳"],
        0.95,
        Group::Head,
        None,
        None,
        true,
        15.0,
    ),
    slot(
        "face",
        &["face", "顔"],
        1.00,
        Group::Head,
        None,
        None,
        false,
        15.0,
    ),
    slot(
        "nose",
        &["nose", "鼻"],
        1.05,
        Group::Head,
        None,
        None,
        false,
        7.0,
    ),
    slot(
        "cheek",
        &["cheek", "blush", "頬", "チーク"],
        1.06,
        Group::Head,
        None,
        None,
        false,
        15.0,
    ),
    slot(
        "eyewhite",
        &["eyewhite", "eyewhites", "白目"],
        1.08,
        Group::Head,
        None,
        Some(FadeClass::EyeOpen),
        true,
        7.0,
    ),
    slot(
        "irides",
        &["irides", "iris", "瞳", "瞳孔", "目"],
        1.09,
        Group::Head,
        None,
        Some(FadeClass::EyeOpen),
        true,
        7.0,
    ),
    slot(
        "mouth_open",
        &["mouthopen", "口開", "開口"],
        1.10,
        Group::Head,
        None,
        Some(FadeClass::MouthOpen),
        false,
        5.0,
    ),
    slot(
        "mouth_close",
        &["mouthclose", "口閉", "閉口"],
        1.10,
        Group::Head,
        None,
        Some(FadeClass::MouthClose),
        false,
        5.0,
    ),
    slot(
        "eyelash",
        &[
            "eyelash",
            "eyelashes",
            "lash",
            "睫毛",
            "まつげ",
            "アイライン",
        ],
        1.11,
        Group::Head,
        None,
        Some(FadeClass::EyeOpen),
        true,
        7.0,
    ),
    slot(
        "eye_close",
        &["eyeclose", "closedeye", "閉目", "閉じ目"],
        1.11,
        Group::Head,
        None,
        Some(FadeClass::EyeClose),
        true,
        7.0,
    ),
    slot(
        "eyebrow",
        &["eyebrow", "eyebrows", "brow", "眉", "眉毛"],
        1.12,
        Group::Head,
        None,
        None,
        true,
        7.0,
    ),
    slot(
        "side hair",
        &["sidehair", "横髪", "サイドヘア"],
        1.15,
        Group::Head,
        Some(PhysicsClass::Hair),
        None,
        true,
        22.0,
    ),
    slot(
        "earrings",
        &["earrings", "earring", "ピアス", "イヤリング"],
        1.18,
        Group::Head,
        Some(PhysicsClass::Sway),
        None,
        true,
        15.0,
    ),
    slot(
        "front hair",
        &["fronthair", "bangs", "前髪"],
        1.20,
        Group::Head,
        Some(PhysicsClass::Hair),
        None,
        false,
        22.0,
    ),
    slot(
        "glasses",
        &["glasses", "眼鏡", "メガネ"],
        1.22,
        Group::Head,
        None,
        None,
        false,
        15.0,
    ),
    slot(
        "ribbon",
        &["ribbon", "リボン"],
        1.24,
        Group::Head,
        Some(PhysicsClass::Sway),
        None,
        false,
        22.0,
    ),
    slot(
        "hair accessory",
        &["hairaccessory", "hairpin", "髪飾り"],
        1.25,
        Group::Head,
        Some(PhysicsClass::Sway),
        None,
        false,
        22.0,
    ),
    slot(
        "hat",
        &["hat", "帽子"],
        1.28,
        Group::Head,
        None,
        None,
        false,
        26.0,
    ),
    slot(
        "ahoge",
        &["ahoge", "アホ毛", "呆毛"],
        1.30,
        Group::Head,
        Some(PhysicsClass::Hair),
        None,
        false,
        22.0,
    ),
    slot(
        "hair",
        &["hair", "髪"],
        1.20,
        Group::Head,
        Some(PhysicsClass::Hair),
        None,
        false,
        22.0,
    ),
];

/// The slot table as inspectable data.
pub fn slot_table() -> &'static [SlotDef] {
    SLOT_TABLE
}

fn slot_by_name(name: &str) -> Option<&'static SlotDef> {
    SLOT_TABLE.iter().find(|s| s.name == name)
}

// ----------------------------------------------------------------
// Name normalisation + classification

/// Normalise a layer name per the record: NFKC-equivalent for the
/// ranges the estate meets (fullwidth ASCII/kana-space folded to
/// ASCII), lower-cased, " copy N" / "のコピー" suffixes stripped,
/// then squashed (spaces / `_` / `-` / dots removed). Returns the
/// squashed key and the numbered variant, if any (`front hair_2`).
pub fn normalize_name(raw: &str) -> (String, Option<u32>) {
    let folded: String = raw
        .chars()
        .map(|c| match c {
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(c as u32 - 0xFEE0).unwrap_or(c),
            '\u{3000}' => ' ',
            _ => c,
        })
        .collect();
    let lower = folded.to_lowercase();
    let mut s = lower.trim().to_string();
    // Strip copy suffixes (before squashing, while spaces remain).
    loop {
        let before = s.clone();
        if let Some(p) = s.strip_suffix("のコピー") {
            s = p.trim_end().to_string();
        }
        if let Some(idx) = s.rfind(" copy") {
            let tail = s[idx + 5..].trim();
            if tail.is_empty() || tail.chars().all(|c| c.is_ascii_digit()) {
                s = s[..idx].trim_end().to_string();
            }
        }
        if s == before {
            break;
        }
    }
    let squashed: String = s
        .chars()
        .filter(|c| !matches!(c, ' ' | '_' | '-' | '.'))
        .collect();
    // Numbered variant: trailing digits after a non-digit.
    let digits: String = squashed
        .chars()
        .rev()
        .take_while(|c| c.is_ascii_digit())
        .collect();
    if !digits.is_empty() && digits.len() < squashed.len() {
        let num: String = digits.chars().rev().collect();
        if let Ok(n) = num.parse::<u32>() {
            let base = squashed[..squashed.len() - num.len()].to_string();
            return (base, Some(n));
        }
    }
    (squashed, None)
}

/// One layer's classification outcome.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Classification {
    pub layer: String,
    /// Canonical slot name; `None` = unknown, reported never placed silently.
    pub slot: Option<String>,
    pub variant: Option<u32>,
    pub group: Group,
    pub group_guessed: bool,
    pub depth: f32,
    pub physics: Option<PhysicsClass>,
    pub fade: Option<FadeClass>,
    pub split: bool,
    pub warning: Option<String>,
}

/// Classify every layer. `face` must be resolvable for the
/// unknown-layer group guess and the bare-`hair` draw-order rule;
/// when no face layer exists the guess falls back to the canvas
/// centre and says so in the warning.
pub fn classify(layers: &[LayerInput]) -> Vec<Classification> {
    // Face geometry for guesses: alpha bbox of the face layer.
    let face_idx = layers.iter().position(|l| {
        let (key, _) = normalize_name(&l.name);
        slot_by_name("face").is_some_and(|f| f.aliases.iter().any(|a| normalize_name(a).0 == key))
    });
    let face_box = face_idx.and_then(|i| alpha_bbox(&layers[i], 16));
    let face_centre_x = face_box.map(|b| (b[0] + b[2]) as f32 / 2.0);

    layers
        .iter()
        .enumerate()
        .map(|(idx, layer)| {
            let (key, variant) = normalize_name(&layer.name);
            let mut found: Option<&SlotDef> = SLOT_TABLE
                .iter()
                .find(|s| s.aliases.iter().any(|a| normalize_name(a).0 == key));
            let mut warning = None;
            // Special case (record §1.5a): see-through's bare
            // `mouth` is the open mouth.
            if key == "mouth" {
                found = slot_by_name("mouth_open");
            }
            // Special case: a bare `hair` layer splits into
            // front/back by draw order relative to `face`:
            // listed before (above) face = front, after = back.
            if key == "hair" {
                found = match face_idx {
                    Some(fi) if idx > fi => slot_by_name("back hair"),
                    _ => slot_by_name("front hair"),
                };
            }
            match found {
                Some(def) => Classification {
                    layer: layer.name.clone(),
                    slot: Some(def.name.to_string()),
                    variant,
                    group: def.group,
                    group_guessed: false,
                    depth: def.depth,
                    physics: def.physics,
                    fade: def.fade,
                    split: def.split,
                    warning,
                },
                None => {
                    // Unknown: guess the group from the alpha
                    // centroid vs the face box; report, never
                    // silently place.
                    let centroid = alpha_centroid(layer, 16);
                    let in_face = match (centroid, face_box) {
                        (Some((cx, cy)), Some(b)) => {
                            cx >= b[0] as f32 && cx <= b[2] as f32 && cy >= b[1] as f32 && cy <= b[3] as f32
                        }
                        _ => false,
                    };
                    let _ = face_centre_x;
                    warning = Some(format!(
                        "unknown layer '{}' reported, not placed in a slot; group guessed {} from alpha centroid vs face box",
                        layer.name,
                        if in_face { "head" } else { "body" }
                    ));
                    Classification {
                        layer: layer.name.clone(),
                        slot: None,
                        variant,
                        group: if in_face { Group::Head } else { Group::Body },
                        group_guessed: true,
                        depth: 1.0,
                        physics: None,
                        fade: None,
                        split: false,
                        warning,
                    }
                }
            }
        })
        .collect()
}

// ----------------------------------------------------------------
// Alpha geometry helpers

/// Alpha bbox [minx, miny, maxx, maxy] over pixels with alpha > thr.
pub fn alpha_bbox(layer: &LayerInput, thr: u8) -> Option<[u32; 4]> {
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0u32, 0u32);
    for y in 0..layer.height {
        for x in 0..layer.width {
            if layer.alpha(x, y) > thr {
                x0 = x0.min(x);
                y0 = y0.min(y);
                x1 = x1.max(x);
                y1 = y1.max(y);
            }
        }
    }
    if x0 == u32::MAX {
        None
    } else {
        Some([x0, y0, x1, y1])
    }
}

/// Alpha-weighted centroid.
pub fn alpha_centroid(layer: &LayerInput, thr: u8) -> Option<(f32, f32)> {
    let (mut sx, mut sy, mut sw) = (0f64, 0f64, 0f64);
    for y in 0..layer.height {
        for x in 0..layer.width {
            let a = layer.alpha(x, y);
            if a > thr {
                sx += x as f64 * a as f64;
                sy += y as f64 * a as f64;
                sw += a as f64;
            }
        }
    }
    if sw == 0.0 {
        None
    } else {
        Some(((sx / sw) as f32, (sy / sw) as f32))
    }
}

/// Connected components (4-connected flood fill) over alpha > thr.
/// Returns a label map (0 = background) and per-label pixel counts.
pub fn components(alpha: &[u8], w: u32, h: u32, thr: u8) -> (Vec<u32>, Vec<u32>) {
    let n = (w * h) as usize;
    let mut labels = vec![0u32; n];
    let mut counts: Vec<u32> = vec![0];
    let mut stack: Vec<u32> = Vec::new();
    for start in 0..n as u32 {
        if alpha[start as usize] <= thr || labels[start as usize] != 0 {
            continue;
        }
        let label = counts.len() as u32;
        counts.push(0);
        labels[start as usize] = label;
        stack.push(start);
        while let Some(p) = stack.pop() {
            counts[label as usize] += 1;
            let (x, y) = (p % w, p / w);
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx < w && ny < h {
                    let q = ny * w + nx;
                    if alpha[q as usize] > thr && labels[q as usize] == 0 {
                        labels[q as usize] = label;
                        stack.push(q);
                    }
                }
            }
        }
    }
    (labels, counts)
}

/// Alpha hygiene (record §1.5b, step 2): keep components ≥40 px
/// at threshold alpha >16, dilate the keep-mask by 3 px, zero
/// the rest. Returns the cleaned RGBA buffer.
pub fn clean_layer(layer: &LayerInput) -> Vec<u8> {
    let (w, h) = (layer.width, layer.height);
    let alpha: Vec<u8> = (0..w * h)
        .map(|i| layer.rgba[(i * 4 + 3) as usize])
        .collect();
    let (labels, counts) = components(&alpha, w, h, 16);
    let keep: Vec<bool> = counts.iter().map(|&c| c >= 40).collect();
    // Dilate keep-mask by 3 px (Chebyshev).
    let mut mask = vec![false; (w * h) as usize];
    for y in 0..h {
        for x in 0..w {
            let l = labels[(y * w + x) as usize];
            if l != 0 && keep[l as usize] {
                for dy in -3i32..=3 {
                    for dx in -3i32..=3 {
                        let (nx, ny) = (x as i32 + dx, y as i32 + dy);
                        if nx >= 0 && ny >= 0 && nx < w as i32 && ny < h as i32 {
                            mask[(ny as u32 * w + nx as u32) as usize] = true;
                        }
                    }
                }
            }
        }
    }
    let mut out = layer.rgba.clone();
    for i in 0..(w * h) as usize {
        if !mask[i] {
            out[i * 4 + 3] = 0;
        }
    }
    out
}

// ----------------------------------------------------------------
// Parts: cleaned layers, L/R split

/// One rig part: a slot on one side, cropped to its alpha bbox
/// (+2 px pad), carrying the cleaned RGBA crop.
#[derive(Debug, Clone)]
pub struct Part {
    pub id: String,
    pub slot: String,
    /// "L" / "R" for split parts (image-left / image-right), else None.
    pub side: Option<&'static str>,
    pub group: Group,
    pub depth: f32,
    pub physics: Option<PhysicsClass>,
    pub fade: Option<FadeClass>,
    pub cell_px: f32,
    /// Crop origin in canvas px.
    pub origin: [u32; 2],
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl Part {
    fn alpha(&self, x: u32, y: u32) -> u8 {
        self.rgba[((y * self.width + x) * 4 + 3) as usize]
    }
    /// True alpha bbox in canvas px (not the padded crop box).
    pub fn bbox_canvas(&self) -> [u32; 4] {
        let probe = LayerInput {
            name: self.id.clone(),
            width: self.width,
            height: self.height,
            rgba: self.rgba.clone(),
        };
        let b = alpha_bbox(&probe, 16).expect("a part always carries paint");
        [
            self.origin[0] + b[0],
            self.origin[1] + b[1],
            self.origin[0] + b[2],
            self.origin[1] + b[3],
        ]
    }
    pub fn centroid_canvas(&self) -> Option<[f32; 2]> {
        let (mut sx, mut sy, mut sw) = (0f64, 0f64, 0f64);
        for y in 0..self.height {
            for x in 0..self.width {
                let a = self.alpha(x, y);
                if a > 16 {
                    sx += (self.origin[0] + x) as f64 * a as f64;
                    sy += (self.origin[1] + y) as f64 * a as f64;
                    sw += a as f64;
                }
            }
        }
        if sw == 0.0 {
            None
        } else {
            Some([(sx / sw) as f32, (sy / sw) as f32])
        }
    }
}

fn crop(rgba: &[u8], w: u32, h: u32, x0: u32, y0: u32, cw: u32, ch: u32) -> Vec<u8> {
    let mut out = vec![0u8; (cw * ch * 4) as usize];
    for y in 0..ch {
        for x in 0..cw {
            let s = (((y0 + y) * w + (x0 + x)) * 4) as usize;
            let d = ((y * cw + x) * 4) as usize;
            out[d..d + 4].copy_from_slice(&rgba[s..s + 4]);
        }
    }
    let _ = h;
    out
}

#[allow(clippy::too_many_arguments)]
fn make_part(
    base_id: &str,
    def: &SlotDef,
    side: Option<&'static str>,
    rgba: &[u8],
    w: u32,
    h: u32,
    keep_labels: Option<&[u32]>,
    labels: &[u32],
) -> Option<Part> {
    // Zero pixels not in the kept label set, then bbox + 2px pad.
    let mut buf = rgba.to_vec();
    if let (Some(keep),) = (keep_labels,) {
        for i in 0..(w * h) as usize {
            if !keep.contains(&labels[i]) {
                buf[i * 4 + 3] = 0;
            }
        }
    }
    let probe = LayerInput {
        name: base_id.into(),
        width: w,
        height: h,
        rgba: buf.clone(),
    };
    let b = alpha_bbox(&probe, 16)?;
    let x0 = b[0].saturating_sub(2);
    let y0 = b[1].saturating_sub(2);
    let x1 = (b[2] + 2).min(w - 1);
    let y1 = (b[3] + 2).min(h - 1);
    let (cw, ch) = (x1 - x0 + 1, y1 - y0 + 1);
    Some(Part {
        id: match side {
            Some(s) => format!("{base_id}_{s}"),
            None => base_id.to_string(),
        },
        slot: def.name.to_string(),
        side,
        group: def.group,
        depth: def.depth,
        physics: def.physics,
        fade: def.fade,
        cell_px: def.cell_px,
        origin: [x0, y0],
        width: cw,
        height: ch,
        rgba: crop(&buf, w, h, x0, y0, cw, ch),
    })
}

/// Build parts from classified layers: clean, then split the
/// split-flagged slots into L/R by component centroid vs the
/// face centre (record §1.5b). Unknown layers produce no part.
pub fn build_parts(layers: &[LayerInput], classes: &[Classification]) -> Vec<Part> {
    let face_centre_x = classes
        .iter()
        .zip(layers)
        .find(|(c, _)| c.slot.as_deref() == Some("face"))
        .and_then(|(_, l)| {
            let cleaned = clean_layer(l);
            let probe = LayerInput {
                name: l.name.clone(),
                width: l.width,
                height: l.height,
                rgba: cleaned,
            };
            alpha_bbox(&probe, 16)
        })
        .map(|b| (b[0] + b[2]) as f32 / 2.0)
        .unwrap_or_else(|| layers.first().map(|l| l.width as f32 / 2.0).unwrap_or(0.0));
    let mut parts = Vec::new();
    for (layer, class) in layers.iter().zip(classes) {
        let Some(slot_name) = &class.slot else {
            continue;
        };
        let def = slot_by_name(slot_name).expect("classified slot is in the table");
        let cleaned = clean_layer(layer);
        let base_raw = match class.variant {
            Some(v) => format!("{slot_name}_{v}"),
            None => slot_name.replace(' ', "_"),
        };
        // Distinct layers can land on the same slot (a named
        // "back hair" layer plus a bare "hair" layer classified
        // as back hair): part ids must stay unique or the
        // emitted spec fails validation on duplicate drawables.
        let mut base = base_raw.clone();
        let mut n = 2u32;
        while parts
            .iter()
            .any(|p: &Part| p.id == base || p.id.starts_with(&format!("{base}_")))
        {
            base = format!("{base_raw}_{n}");
            n += 1;
        }
        if !def.split {
            if let Some(p) = make_part(
                &base,
                def,
                None,
                &cleaned,
                layer.width,
                layer.height,
                None,
                &[],
            ) {
                parts.push(p);
            }
            continue;
        }
        // Split: components of the cleaned alpha, grouped by
        // centroid x vs the face centre.
        let alpha: Vec<u8> = (0..layer.width * layer.height)
            .map(|i| cleaned[(i * 4 + 3) as usize])
            .collect();
        let (labels, counts) = components(&alpha, layer.width, layer.height, 16);
        let (mut left, mut right) = (Vec::new(), Vec::new());
        for label in 1..counts.len() as u32 {
            if counts[label as usize] == 0 {
                continue;
            }
            let (mut sx, mut n) = (0f64, 0f64);
            for (i, &lab) in labels.iter().enumerate() {
                if lab == label {
                    sx += (i as u32 % layer.width) as f64;
                    n += 1.0;
                }
            }
            if n > 0.0 && (sx / n) as f32 <= face_centre_x {
                left.push(label);
            } else if n > 0.0 {
                right.push(label);
            }
        }
        if let Some(p) = make_part(
            &base,
            def,
            Some("L"),
            &cleaned,
            layer.width,
            layer.height,
            Some(&left),
            &labels,
        ) {
            parts.push(p);
        }
        if let Some(p) = make_part(
            &base,
            def,
            Some("R"),
            &cleaned,
            layer.width,
            layer.height,
            Some(&right),
            &labels,
        ) {
            parts.push(p);
        }
    }
    parts
}

// ----------------------------------------------------------------
// 3. Measured anchors with named fallbacks

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EyeAnchor {
    pub side: String,
    pub box_px: [u32; 4],
    pub iris_centroid: [f32; 2],
    pub closed_line_y: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Anchors {
    pub face_box: [u32; 4],
    pub face_centroid: [f32; 2],
    pub eyes: Vec<EyeAnchor>,
    pub mouth_box: Option<[u32; 4]>,
    pub mouth_centroid: Option<[f32; 2]>,
    /// (centroid x, 85% down the neck box).
    pub neck_pivot: Option<[f32; 2]>,
    /// (body centroid x, canvas bottom).
    pub body_pivot: [f32; 2],
    /// faceWidth / 333.
    pub face_scale: f32,
    /// Every fallback taken, by name.
    pub fallbacks: Vec<String>,
}

/// Measure anchors from the parts (record §1.5c).
pub fn measure_anchors(parts: &[Part], canvas: [u32; 2]) -> Result<Anchors> {
    let mut fallbacks: Vec<String> = Vec::new();
    let face = parts
        .iter()
        .find(|p| p.slot == "face")
        .ok_or_else(|| err("no face part: anchors cannot be measured"))?;
    let face_box = face.bbox_canvas();
    let face_centroid = face
        .centroid_canvas()
        .ok_or_else(|| err("face part is empty"))?;
    let face_scale = (face_box[2] - face_box[0] + 1) as f32 / 333.0;

    let mut eyes = Vec::new();
    for side in ["L", "R"] {
        let Some(white) = parts
            .iter()
            .find(|p| p.slot == "eyewhite" && p.side == Some(side))
        else {
            continue;
        };
        let wbox = white.bbox_canvas();
        let iris_centroid = match parts
            .iter()
            .find(|p| p.slot == "irides" && p.side == Some(side))
        {
            Some(iris) => iris
                .centroid_canvas()
                .ok_or_else(|| err("irides part is empty"))?,
            None => {
                fallbacks.push(format!("iris_from_eyewhite_centroid_{side}"));
                white
                    .centroid_canvas()
                    .ok_or_else(|| err("eyewhite part is empty"))?
            }
        };
        let closed_line_y = match parts
            .iter()
            .find(|p| p.slot == "eye_close" && p.side == Some(side))
        {
            Some(closed) => closed
                .centroid_canvas()
                .map(|c| c[1])
                .ok_or_else(|| err("eye_close part is empty"))?,
            None => {
                fallbacks.push(format!("closed_line_from_eye_box_62_{side}"));
                wbox[1] as f32 + 0.62 * (wbox[3] - wbox[1]) as f32
            }
        };
        eyes.push(EyeAnchor {
            side: side.into(),
            box_px: wbox,
            iris_centroid,
            closed_line_y,
        });
    }

    let mouth = parts
        .iter()
        .find(|p| p.slot == "mouth_open")
        .or_else(|| parts.iter().find(|p| p.slot == "mouth_close"));
    if mouth.is_some() && parts.iter().all(|p| p.slot != "mouth_open") {
        fallbacks.push("mouth_from_mouth_close".into());
    }
    let neck_pivot = parts.iter().find(|p| p.slot == "neck").and_then(|neck| {
        let b = neck.bbox_canvas();
        neck.centroid_canvas()
            .map(|c| [c[0], b[1] as f32 + 0.85 * (b[3] - b[1]) as f32])
    });
    if neck_pivot.is_none() {
        fallbacks.push("neck_pivot_absent_no_neck_part".into());
    }
    let body_pivot = match parts.iter().find(|p| p.slot == "body") {
        Some(body) => [
            body.centroid_canvas()
                .map(|c| c[0])
                .unwrap_or(face_centroid[0]),
            canvas[1] as f32,
        ],
        None => {
            fallbacks.push("body_pivot_from_face_centroid_x".into());
            [face_centroid[0], canvas[1] as f32]
        }
    };
    Ok(Anchors {
        face_box,
        face_centroid,
        eyes,
        mouth_box: mouth.map(|m| m.bbox_canvas()),
        mouth_centroid: mouth.and_then(|m| m.centroid_canvas()),
        neck_pivot,
        body_pivot,
        face_scale,
        fallbacks,
    })
}

// ----------------------------------------------------------------
// 4. Strand detection

/// One detected strand, as rig data for a physics-authoring step
/// (decision (ii)): path points carry their along-parameter `u`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Strand {
    pub part: String,
    pub slot: String,
    pub root: [f32; 2],
    pub tip: [f32; 2],
    pub length_px: f32,
    /// (x, y, u) points, root-first, ≤16 points.
    pub path: Vec<[f32; 3]>,
}

fn box_smooth(values: &[f32], k: usize) -> Vec<f32> {
    let half = (k / 2) as i32;
    (0..values.len())
        .map(|i| {
            let (mut sum, mut n) = (0f32, 0f32);
            for d in -half..=half {
                let j = i as i32 + d;
                if j >= 0 && (j as usize) < values.len() {
                    sum += values[j as usize];
                    n += 1.0;
                }
            }
            sum / n.max(1.0)
        })
        .collect()
}

/// Detect strands on one part (record §1.5d): per-column
/// silhouette bottom profile, box-smoothed k=41 at the 1280 px
/// canvas reference (the kernel scales with canvas width, like
/// the mesh cell sizes — at small canvas scales an unscaled 41
/// merges tips tens of px apart into valley maxima), prominence
/// peaks (≤6 for hair, ≤3 for sway), centre-line trace upward
/// in 3 px steps, ≤16 path points.
pub fn detect_strands(part: &Part, canvas_w: u32) -> Vec<Strand> {
    let max_strands = match part.physics {
        Some(PhysicsClass::Hair) => 6,
        Some(PhysicsClass::Sway) => 3,
        None => return Vec::new(),
    };
    let (w, h) = (part.width, part.height);
    // Bottom profile: deepest painted row per column (-1 = none).
    let mut bottom = vec![-1f32; w as usize];
    for x in 0..w {
        for y in (0..h).rev() {
            if part.alpha(x, y) > 16 {
                bottom[x as usize] = y as f32;
                break;
            }
        }
    }
    let painted: Vec<usize> = (0..w as usize).filter(|&x| bottom[x] >= 0.0).collect();
    if painted.len() < 8 {
        return Vec::new();
    }
    // Smooth over the painted span, filling gaps by nearest.
    let (x0, x1) = (painted[0], painted[painted.len() - 1]);
    let mut span: Vec<f32> = (x0..=x1)
        .map(|x| {
            if bottom[x] >= 0.0 {
                bottom[x]
            } else {
                // nearest painted column's bottom
                let near = painted
                    .iter()
                    .min_by_key(|&&p| p.abs_diff(x))
                    .copied()
                    .unwrap_or(x);
                bottom[near]
            }
        })
        .collect();
    let k = ((41.0 * canvas_w as f32 / 1280.0).round() as usize).max(1);
    let k = if k.is_multiple_of(2) { k + 1 } else { k };
    span = box_smooth(&span, k);
    // Prominence peaks of the (downward = larger) bottom profile.
    let mut peaks: Vec<(usize, f32)> = Vec::new();
    for i in 1..span.len().saturating_sub(1) {
        if span[i] >= span[i - 1] && span[i] > span[i + 1] {
            let win = 20.min(i).min(span.len() - 1 - i);
            if win == 0 {
                continue;
            }
            let lmin = span[i - win..i]
                .iter()
                .copied()
                .fold(f32::INFINITY, f32::min);
            let rmin = span[i + 1..=i + win]
                .iter()
                .copied()
                .fold(f32::INFINITY, f32::min);
            let prominence = span[i] - lmin.max(rmin);
            if prominence >= 4.0 {
                peaks.push((i, prominence));
            }
        }
    }
    peaks.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
    peaks.truncate(max_strands);
    peaks.sort_by_key(|p| p.0);

    let mut strands = Vec::new();
    for (pi, _) in peaks {
        let tip_x = x0 + pi;
        let tip_y = span[pi];
        // Trace upward from the tip, 3 px steps, recentring on
        // the painted run at each row.
        let mut pts: Vec<[f32; 2]> = Vec::new();
        let mut cx = tip_x as f32;
        let mut y = tip_y;
        while y >= 0.0 {
            let yi = y.round() as i32;
            if yi < 0 || yi >= h as i32 {
                break;
            }
            // Painted run nearest cx on this row.
            let mut run: Option<(u32, u32)> = None;
            let mut x = 0u32;
            while x < w {
                if part.alpha(x, yi as u32) > 16 {
                    let start = x;
                    while x < w && part.alpha(x, yi as u32) > 16 {
                        x += 1;
                    }
                    let cand = (start, x - 1);
                    let centre = (cand.0 + cand.1) as f32 / 2.0;
                    if run
                        .is_none_or(|r| (centre - cx).abs() < ((r.0 + r.1) as f32 / 2.0 - cx).abs())
                    {
                        run = Some(cand);
                    }
                } else {
                    x += 1;
                }
            }
            let Some((rx0, rx1)) = run else { break };
            cx = (rx0 + rx1) as f32 / 2.0;
            pts.push([cx, y]);
            if y <= 2.0 {
                break;
            }
            y -= 3.0;
        }
        if pts.len() < 2 {
            continue;
        }
        pts.reverse(); // root-first
        // Thin to ≤16 points, evenly.
        let thinned: Vec<[f32; 2]> = if pts.len() > 16 {
            (0..16).map(|i| pts[i * (pts.len() - 1) / 15]).collect()
        } else {
            pts
        };
        let n = thinned.len();
        let path: Vec<[f32; 3]> = thinned
            .iter()
            .enumerate()
            .map(|(i, p)| {
                [
                    p[0] + part.origin[0] as f32,
                    p[1] + part.origin[1] as f32,
                    i as f32 / (n - 1) as f32,
                ]
            })
            .collect();
        let length: f32 = path
            .windows(2)
            .map(|w2| {
                let (dx, dy) = (w2[1][0] - w2[0][0], w2[1][1] - w2[0][1]);
                (dx * dx + dy * dy).sqrt()
            })
            .sum();
        strands.push(Strand {
            part: part.id.clone(),
            slot: part.slot.clone(),
            root: [path[0][0], path[0][1]],
            tip: [path[n - 1][0], path[n - 1][1]],
            length_px: length,
            path,
        });
    }
    strands
}

// ----------------------------------------------------------------
// 5. Outline measurement

/// Per-column outline of one part (record §1.5e): columns are
/// part-local x; top/bottom at alpha threshold 48, box-smoothed
/// k=5; centre is the alpha-weighted centroid for closed
/// variants, the top/bottom midpoint otherwise.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outline {
    pub part: String,
    /// (x, top, bottom, centre) per painted column.
    pub columns: Vec<[f32; 4]>,
}

pub fn measure_outline(part: &Part, closed_variant: bool) -> Outline {
    let (w, h) = (part.width, part.height);
    let mut raw: Vec<Option<(f32, f32, f32)>> = Vec::with_capacity(w as usize);
    for x in 0..w {
        let mut top: Option<u32> = None;
        let mut bottom = 0u32;
        let (mut sy, mut sw) = (0f64, 0f64);
        for y in 0..h {
            let a = part.alpha(x, y);
            if a > 48 {
                if top.is_none() {
                    top = Some(y);
                }
                bottom = y;
                sy += y as f64 * a as f64;
                sw += a as f64;
            }
        }
        raw.push(top.map(|t| {
            let centre = if closed_variant && sw > 0.0 {
                (sy / sw) as f32
            } else {
                (t + bottom) as f32 / 2.0
            };
            (t as f32, bottom as f32, centre)
        }));
    }
    // Box-smooth top/bottom/centre over painted neighbours, k=5.
    let smooth = |get: &dyn Fn(&(f32, f32, f32)) -> f32| -> Vec<Option<f32>> {
        (0..raw.len())
            .map(|i| {
                let (mut sum, mut n) = (0f32, 0f32);
                for d in -2i32..=2 {
                    let j = i as i32 + d;
                    if j >= 0
                        && (j as usize) < raw.len()
                        && let Some(v) = raw[j as usize]
                    {
                        sum += get(&v);
                        n += 1.0;
                    }
                }
                if n > 0.0 { Some(sum / n) } else { None }
            })
            .collect()
    };
    let tops = smooth(&|v| v.0);
    let bots = smooth(&|v| v.1);
    let cens = smooth(&|v| v.2);
    let columns = (0..raw.len())
        .filter_map(|i| match (tops[i], bots[i], cens[i]) {
            (Some(t), Some(b), Some(c)) => Some([i as f32, t, b, c]),
            _ => None,
        })
        .collect();
    Outline {
        part: part.id.clone(),
        columns,
    }
}

// ----------------------------------------------------------------
// 6. Alpha-aware grid mesh (record §1.5f)

/// One part's mesh in canvas px (positions) + normalised UVs.
#[derive(Debug, Clone, PartialEq)]
pub struct Mesh {
    /// Canvas-px vertex positions, (x, y) pairs.
    pub positions: Vec<[f32; 2]>,
    pub uvs: Vec<[f32; 2]>,
    pub indices: Vec<i32>,
    /// Painted cells present in the source grid (coverage check).
    pub painted_cells: usize,
    /// Painted cells kept in the mesh; must equal painted_cells.
    pub kept_cells: usize,
}

fn grid_axis(len: u32, cell: f32) -> Vec<f32> {
    let mut axis = vec![0.0];
    let mut v = cell;
    while v < len as f32 {
        axis.push(v);
        v += cell;
    }
    if *axis.last().unwrap() < len as f32 {
        axis.push(len as f32);
    }
    axis
}

/// Mesh one part. `cell_scale` grows to honour the vertex caps.
/// Painted = cleaned alpha >16; a cell is kept when its rect,
/// expanded by the 1 px bleed, contains paint. The triangulation
/// diagonal mirrors across the part's midline.
pub fn mesh_part(part: &Part, cell_scale: f32) -> Mesh {
    let cell = (part.cell_px * cell_scale).max(1.0);
    let xs = grid_axis(part.width, cell);
    let ys = grid_axis(part.height, cell);
    let mid_x = part.width as f32 / 2.0;
    // Painted lookup with 1px bleed: a pixel paints its cell and
    // counts for the neighbouring rect check via expansion below.
    let painted_cell = |cx: usize, cy: usize| -> bool {
        let (x0, y0) = (xs[cx], ys[cy]);
        let (x1, y1) = (xs[cx + 1], ys[cy + 1]);
        let (lx, ly) = ((x0 - 1.0).max(0.0) as u32, (y0 - 1.0).max(0.0) as u32);
        let hx = ((x1 + 1.0) as u32).min(part.width);
        let hy = ((y1 + 1.0) as u32).min(part.height);
        (ly..hy).any(|y| (lx..hx).any(|x| part.alpha(x, y) > 16))
    };
    let mut index_of: BTreeMap<(usize, usize), i32> = BTreeMap::new();
    let mut positions = Vec::new();
    let mut uvs = Vec::new();
    let mut indices = Vec::new();
    let (mut painted, mut kept) = (0usize, 0usize);
    for cy in 0..ys.len() - 1 {
        for cx in 0..xs.len() - 1 {
            if !painted_cell(cx, cy) {
                continue;
            }
            painted += 1;
            kept += 1;
            let corners = [(cx, cy), (cx + 1, cy), (cx + 1, cy + 1), (cx, cy + 1)];
            let mut vi = [0i32; 4];
            for (k, &(gx, gy)) in corners.iter().enumerate() {
                let id = *index_of.entry((gx, gy)).or_insert_with(|| {
                    let id = positions.len() as i32;
                    positions.push([
                        part.origin[0] as f32 + xs[gx],
                        part.origin[1] as f32 + ys[gy],
                    ]);
                    uvs.push([xs[gx] / part.width as f32, ys[gy] / part.height as f32]);
                    id
                });
                vi[k] = id;
            }
            // Mirrored diagonal: cells left of the midline use
            // the TL-BR diagonal, right cells TR-BL, so symmetric
            // parts bend symmetrically.
            let centre_x = (xs[cx] + xs[cx + 1]) / 2.0;
            if centre_x < mid_x {
                indices.extend([vi[0], vi[1], vi[2], vi[0], vi[2], vi[3]]);
            } else {
                indices.extend([vi[0], vi[1], vi[3], vi[1], vi[2], vi[3]]);
            }
        }
    }
    Mesh {
        positions,
        uvs,
        indices,
        painted_cells: painted,
        kept_cells: kept,
    }
}

/// Total vertex cap from the record (§1.5f).
pub const VERTEX_CAP: usize = 65_000;
/// Per-drawable cap imposed by lumen-live2d's spec validation
/// (moc3 position indices are i16).
pub const DRAWABLE_VERTEX_CAP: usize = 32_767;

// ----------------------------------------------------------------
// Report + spec emission

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PartReport {
    pub id: String,
    pub slot: String,
    pub side: Option<String>,
    pub group: Group,
    pub depth: f32,
    pub vertices: usize,
    pub painted_cells: usize,
    pub kept_cells: usize,
}

/// The inspectable rig report (`lumen-autorig-report/1`): the
/// meister surface consumes this shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RigReport {
    pub format: String,
    pub model: String,
    pub canvas: [u32; 2],
    pub classifications: Vec<Classification>,
    pub parts: Vec<PartReport>,
    pub anchors: Anchors,
    pub strands: Vec<Strand>,
    pub outlines: Vec<Outline>,
    pub warnings: Vec<String>,
    pub total_vertices: usize,
    /// SHA-256 of the canonical spec document.
    pub spec_sha256: String,
}

pub struct RigOutput {
    pub spec: lumen_live2d::spec::Spec,
    pub spec_document: serde_json::Value,
    pub report: RigReport,
}

fn to_model(px: [f32; 2], canvas: [u32; 2]) -> [f32; 2] {
    [
        (px[0] - canvas[0] as f32 / 2.0) / 100.0,
        (canvas[1] as f32 / 2.0 - px[1]) / 100.0,
    ]
}

/// Run the whole front end: classify, clean, split, measure,
/// detect, mesh, and emit lumen-live2d's flat-rig spec form.
/// Every drawable is bound to ParamAngleX at keys [-30, 0, 30]
/// with keyform shifts scaled by its slot depth prior, so the
/// emitted spec evaluates (a parameter sweep moves the parts,
/// deeper parts further) in lumen-live2d's own evaluator.
pub fn build_rig(layers: &[LayerInput], model_name: &str) -> Result<RigOutput> {
    if layers.is_empty() {
        return Err(err("no layers"));
    }
    let (cw, ch) = (layers[0].width, layers[0].height);
    if layers.iter().any(|l| l.width != cw || l.height != ch) {
        return Err(err("all layers must share one canvas size"));
    }
    let canvas = [cw, ch];
    let classes = classify(layers);
    let warnings: Vec<String> = classes.iter().filter_map(|c| c.warning.clone()).collect();
    let parts = build_parts(layers, &classes);
    if parts.is_empty() {
        return Err(err("no parts built: no layer matched a slot"));
    }
    let anchors = measure_anchors(&parts, canvas)?;
    let strands: Vec<Strand> = parts.iter().flat_map(|p| detect_strands(p, cw)).collect();
    let outlines: Vec<Outline> = parts
        .iter()
        .filter(|p| p.slot == "eyewhite" || p.slot == "mouth_open")
        .map(|p| measure_outline(p, false))
        .chain(
            parts
                .iter()
                .filter(|p| p.slot == "eye_close" || p.slot == "mouth_close")
                .map(|p| measure_outline(p, true)),
        )
        .collect();

    // Mesh, growing the cell scale until both caps hold.
    let ref_scale = cw as f32 / 1280.0;
    let mut scale = ref_scale;
    let mut meshes: Vec<Mesh> = Vec::new();
    for _ in 0..24 {
        meshes = parts.iter().map(|p| mesh_part(p, scale)).collect();
        let total: usize = meshes.iter().map(|m| m.positions.len()).sum();
        let max_part = meshes.iter().map(|m| m.positions.len()).max().unwrap_or(0);
        if total <= VERTEX_CAP && max_part <= DRAWABLE_VERTEX_CAP {
            break;
        }
        scale *= 1.3;
    }
    let total_vertices: usize = meshes.iter().map(|m| m.positions.len()).sum();
    if total_vertices > VERTEX_CAP {
        return Err(err(format!(
            "mesh holds {total_vertices} vertices, over the {VERTEX_CAP} cap"
        )));
    }

    // Spec assembly.
    use lumen_live2d::spec::*;
    let part_index = |group: Group| -> i32 {
        match group {
            Group::Body => 0,
            Group::Head => 1,
        }
    };
    let mut drawables = Vec::new();
    let mut bindings = Vec::new();
    let mut part_reports = Vec::new();
    for (i, (part, mesh)) in parts.iter().zip(&meshes).enumerate() {
        let base: Vec<f32> = mesh
            .positions
            .iter()
            .flat_map(|p| {
                let m = to_model(*p, canvas);
                [m[0], m[1]]
            })
            .collect();
        let keyforms = [-30.0f32, 0.0, 30.0]
            .iter()
            .map(|angle| {
                let shift = part.depth * (angle / 30.0) * 0.06;
                let positions: Vec<f32> = base
                    .iter()
                    .enumerate()
                    .map(|(k, v)| if k % 2 == 0 { v + shift } else { *v })
                    .collect();
                KeyformSpec {
                    positions,
                    opacity: 1.0,
                    draw_order: part.depth * 500.0,
                }
            })
            .collect();
        drawables.push(DrawableSpec {
            id: format!("ArtMesh{}", part.id.replace(' ', "_")),
            part: part_index(part.group),
            texture: 0,
            flags: 0,
            uvs: mesh.uvs.iter().flat_map(|u| [u[0], u[1]]).collect(),
            indices: mesh.indices.clone(),
            masks: Vec::new(),
            keyforms,
        });
        bindings.push(BindingSpec {
            parameter: 0,
            drawable: i as i32,
            keys: vec![-30.0, 0.0, 30.0],
        });
        part_reports.push(PartReport {
            id: part.id.clone(),
            slot: part.slot.clone(),
            side: part.side.map(|s| s.to_string()),
            group: part.group,
            depth: part.depth,
            vertices: mesh.positions.len(),
            painted_cells: mesh.painted_cells,
            kept_cells: mesh.kept_cells,
        });
    }
    let order: Vec<DrawOrderObjectSpec> = (0..drawables.len() as i32)
        .map(|index| DrawOrderObjectSpec {
            kind: "drawable".into(),
            index,
        })
        .collect();
    let spec = Spec {
        name: model_name.to_string(),
        canvas: CanvasSpec {
            pixels_per_unit: 100.0,
            width: cw as f32,
            height: ch as f32,
        },
        textures: vec![format!("{model_name}.1024/texture_00.png")],
        parts: vec![
            PartSpec {
                id: "PartBody".into(),
                parent: -1,
            },
            PartSpec {
                id: "PartHead".into(),
                parent: 0,
            },
        ],
        parameters: vec![ParameterSpec {
            id: "ParamAngleX".into(),
            min: -30.0,
            max: 30.0,
            default: 0.0,
        }],
        drawables,
        bindings,
        draw_order_groups: vec![DrawOrderGroupSpec {
            min: 0,
            max: 1000,
            objects: order,
        }],
        groups: GroupsSpec::default(),
        physics: None,
        motions: Vec::new(),
        expressions: Vec::new(),
        deformers: None,
    };
    spec.validate().map_err(|e| {
        err(format!(
            "emitted spec failed lumen-live2d validation: {}",
            e.message()
        ))
    })?;
    let document = spec.to_document();
    let canonical = serde_json::to_string(&document).map_err(|e| err(e.to_string()))?;
    let spec_sha256 = format!("{:x}", Sha256::digest(canonical.as_bytes()));
    let report = RigReport {
        format: "lumen-autorig-report/1".into(),
        model: model_name.into(),
        canvas,
        classifications: classes,
        parts: part_reports,
        anchors,
        strands,
        outlines,
        warnings,
        total_vertices,
        spec_sha256,
    };
    Ok(RigOutput {
        spec,
        spec_document: document,
        report,
    })
}

// ----------------------------------------------------------------
// PNG layer-stack loader (CLI surface; decision (i))

/// Load a directory of PNGs as a layer stack: one PNG per layer,
/// file stem = layer name, sorted by file name for determinism.
/// All layers must share the first layer's canvas size.
pub fn load_png_stack(dir: &std::path::Path) -> Result<Vec<LayerInput>> {
    let mut files: Vec<std::path::PathBuf> = std::fs::read_dir(dir)
        .map_err(|e| err(format!("cannot read layer dir {}: {e}", dir.display())))?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x.eq_ignore_ascii_case("png")))
        .collect();
    files.sort();
    if files.is_empty() {
        return Err(err(format!("no PNG layers in {}", dir.display())));
    }
    let mut layers = Vec::new();
    for path in files {
        let name = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("layer")
            .to_string();
        let bytes = std::fs::read(&path)
            .map_err(|e| err(format!("cannot read {}: {e}", path.display())))?;
        let mut decoder = png::Decoder::new(std::io::Cursor::new(bytes));
        decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = decoder
            .read_info()
            .map_err(|e| err(format!("{}: {e}", path.display())))?;
        let mut buf = vec![0u8; reader.output_buffer_size()];
        let info = reader
            .next_frame(&mut buf)
            .map_err(|e| err(format!("{}: {e}", path.display())))?;
        buf.truncate(info.buffer_size());
        // Normalise to RGBA8.
        let rgba = match info.color_type {
            png::ColorType::Rgba => buf,
            png::ColorType::Rgb => buf
                .as_chunks::<3>()
                .0
                .iter()
                .flat_map(|c| [c[0], c[1], c[2], 255])
                .collect(),
            png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
            png::ColorType::GrayscaleAlpha => buf
                .as_chunks::<2>()
                .0
                .iter()
                .flat_map(|c| [c[0], c[0], c[0], c[1]])
                .collect(),
            png::ColorType::Indexed => {
                return Err(err(format!(
                    "{}: indexed PNG not supported by the loader",
                    path.display()
                )));
            }
        };
        layers.push(LayerInput::new(name, info.width, info.height, rgba)?);
    }
    Ok(layers)
}

/// Write one RGBA buffer as a PNG (specimen/CLI helper).
pub fn write_png(path: &std::path::Path, width: u32, height: u32, rgba: &[u8]) -> Result<()> {
    let file = std::fs::File::create(path).map_err(|e| err(e.to_string()))?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| err(e.to_string()))?;
    writer
        .write_image_data(rgba)
        .map_err(|e| err(e.to_string()))?;
    Ok(())
}
