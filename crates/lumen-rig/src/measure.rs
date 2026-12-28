//! The measurement pass: role-named PNG layers in, pixel
//! measurements out. Deterministic, pixels only — the estate
//! mirror of upstream `packages/editor/src/layer-measure.ts` +
//! `alpha-bbox.ts`, reduced to the core role set (spec §2).
//!
//! Conventions (spec §2, upstream): a pixel counts as coverage at
//! alpha ≥ 0.5 (alpha ≥ 128, upstream's occlusion edge /
//! `ALPHA_OPAQUE`); the head's half-width is the face layer's alpha
//! span across the row band (±10 rows, upstream `HEAD_BAND`) of the
//! eye boxes' centres; the atlas crop is the alpha box grown 1 px
//! (upstream `detectAlphaBbox` growth; upstream's box threshold is
//! alpha ≥ 8 — the estate report's box is the ≥ 0.5 box, and the
//! crop growth is applied to it).

use serde::Serialize;

use crate::png::RgbaImage;

/// The core role set (spec §2). Required: `face`, `eye_L`, `eye_R`,
/// and `mouth` or the whole lip set.
pub const CORE_ROLES: &[&str] = &[
    "hair_back",
    "body",
    "arm_L",
    "arm_R",
    "face",
    "blush_L",
    "blush_R",
    "nose",
    "mouth",
    "mouth_inner",
    "lip_lower",
    "lip_upper",
    "eye_L",
    "eye_R",
    "iris_L",
    "iris_R",
    "lash_L",
    "lash_R",
    "brow_L",
    "brow_R",
    "hair_side_L",
    "hair_side_R",
    "hair_front",
];

/// The lip set, back to front.
pub const LIP_ROLES: [&str; 3] = ["mouth_inner", "lip_lower", "lip_upper"];

/// Draw order (back to front) for the core roles — upstream
/// `ROLE_TABLE` restricted to the core set.
pub const ROLE_ORDER: &[&str] = &[
    "hair_back",
    "body",
    "arm_L",
    "arm_R",
    "face",
    "blush_L",
    "blush_R",
    "nose",
    "mouth",
    "mouth_inner",
    "lip_lower",
    "lip_upper",
    "eye_L",
    "eye_R",
    "iris_L",
    "iris_R",
    "lash_L",
    "lash_R",
    "brow_L",
    "brow_R",
    "hair_side_L",
    "hair_side_R",
    "hair_front",
];

/// Half-height of the eye-row band the head span is taken over
/// (upstream `HEAD_BAND`).
pub const HEAD_BAND: i64 = 10;
/// Alpha at or above this (of 255) is coverage: alpha ≥ 0.5.
pub const ALPHA_COVER: u8 = 128;
/// A pixel darker than this share of the region's median luminance
/// is line/interior work (upstream `DARK_SHARE`).
pub const DARK_SHARE: f64 = 0.55;

/// One decoded layer, handed to the measurer.
#[derive(Debug, Clone)]
pub struct LayerImage {
    pub role: String,
    pub image: RgbaImage,
}

/// An alpha bounding box, top-left origin image space.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bbox {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

impl Bbox {
    pub fn right(&self) -> u32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> u32 {
        self.y + self.h
    }
    pub fn centre(&self) -> (f64, f64) {
        (
            f64::from(self.x) + f64::from(self.w) / 2.0,
            f64::from(self.y) + f64::from(self.h) / 2.0,
        )
    }
    /// The box grown by `pad` px on each side, clamped to the canvas.
    pub fn grown(&self, pad: u32, canvas_w: u32, canvas_h: u32) -> Bbox {
        let x = self.x.saturating_sub(pad);
        let y = self.y.saturating_sub(pad);
        let right = (self.right() + pad).min(canvas_w);
        let bottom = (self.bottom() + pad).min(canvas_h);
        Bbox {
            x,
            y,
            w: right - x,
            h: bottom - y,
        }
    }
}

/// One layer's measurements.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LayerMeasure {
    pub role: String,
    /// Alpha bounding box (alpha ≥ 0.5), image space.
    pub bbox: Bbox,
    /// Alpha-weighted centroid, image space.
    pub centroid: [f64; 2],
    /// Count of coverage pixels (alpha ≥ 0.5).
    pub coverage: u64,
    /// The art touches the canvas edge (cropped art warning).
    pub touches_edge: bool,
}

/// The whole layer set's measurement report.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct MeasureReport {
    pub canvas: [u32; 2],
    pub layers: Vec<LayerMeasure>,
    /// Head half-width at the eye row, px.
    pub head_half_width: f64,
    /// The canvas row the head span was measured at.
    pub eye_row: f64,
    /// Mouth interior dark runs: `[rows, cols]` inside the mouth
    /// region, when a mouth (or lip set) is present.
    pub mouth_dark: Option<[u32; 2]>,
    /// Fit flags, by name (iris wrong size for its eye, ...).
    pub flags: Vec<String>,
    /// Fitted full-turn feature shift, px (model +x at AngleX max).
    pub turn_shift_x: f64,
    /// Fitted full-nod feature shift, px.
    pub turn_shift_y: f64,
    /// Whether the fitted shift was clamped to the room the art
    /// leaves (reported, never silent — spec §2).
    pub turn_clamped: bool,
}

impl MeasureReport {
    pub fn layer(&self, role: &str) -> Option<&LayerMeasure> {
        self.layers.iter().find(|l| l.role == role)
    }
}

/// Role-set validation shared by measure and rig: unknown role,
/// duplicate role, missing required role, partial/mixed lip set,
/// arm without body, side hair without front hair — each refused
/// by name.
pub fn check_roles(roles: &[&str]) -> Result<(), String> {
    let has = |r: &str| roles.contains(&r);
    for r in roles {
        if !CORE_ROLES.contains(r) {
            return Err(format!(
                "layers: unknown role \"{r}\" (expected one of the core roles: {})",
                CORE_ROLES.join(", ")
            ));
        }
    }
    for (i, r) in roles.iter().enumerate() {
        if roles[..i].contains(r) {
            return Err(format!("layers: role \"{r}\" is named twice"));
        }
    }
    for required in ["face", "eye_L", "eye_R"] {
        if !has(required) {
            return Err(format!("layers: missing required role {required}"));
        }
    }
    let lips_present: Vec<&str> = LIP_ROLES.iter().filter(|r| has(r)).copied().collect();
    if lips_present.is_empty() {
        if !has("mouth") {
            return Err(
                "layers: missing required role mouth (or the lip set mouth_inner, lip_lower, lip_upper)"
                    .to_string(),
            );
        }
    } else if lips_present.len() < LIP_ROLES.len() {
        let missing: Vec<&str> = LIP_ROLES.iter().filter(|r| !has(r)).copied().collect();
        return Err(format!(
            "layers: the lip set is partial: missing {}",
            missing.join(", ")
        ));
    } else if has("mouth") {
        return Err(
            "layers: the lip set cannot be mixed with mouth (the lip set replaces the mouth drawing)"
                .to_string(),
        );
    }
    for side in ["L", "R"] {
        if has(&format!("arm_{side}")) && !has("body") {
            return Err(format!(
                "layers: arm_{side} needs a body layer (an arm hangs from the body's shoulder)"
            ));
        }
        if has(&format!("hair_side_{side}")) && !has("hair_front") {
            return Err(format!(
                "layers: hair_side_{side} needs a hair_front layer (a side lock's root hides under the bangs)"
            ));
        }
    }
    Ok(())
}

fn measure_one(layer: &LayerImage) -> Result<LayerMeasure, String> {
    let img = &layer.image;
    let (w, h) = (img.width, img.height);
    let mut min_x = w;
    let mut min_y = h;
    let mut max_x: i64 = -1;
    let mut max_y: i64 = -1;
    let mut coverage: u64 = 0;
    let mut sum_a = 0.0f64;
    let mut sum_x = 0.0f64;
    let mut sum_y = 0.0f64;
    for y in 0..h {
        for x in 0..w {
            let a = img.rgba[(y as usize * w as usize + x as usize) * 4 + 3];
            if a >= ALPHA_COVER {
                coverage += 1;
                if x < min_x {
                    min_x = x;
                }
                if y < min_y {
                    min_y = y;
                }
                if i64::from(x) > max_x {
                    max_x = i64::from(x);
                }
                if i64::from(y) > max_y {
                    max_y = i64::from(y);
                }
                let weight = f64::from(a) / 255.0;
                sum_a += weight;
                sum_x += weight * f64::from(x);
                sum_y += weight * f64::from(y);
            }
        }
    }
    if coverage == 0 {
        return Err(format!(
            "layers: layer \"{}\" is a zero-alpha layer (no pixel at alpha >= 0.5)",
            layer.role
        ));
    }
    let bbox = Bbox {
        x: min_x,
        y: min_y,
        w: (max_x - i64::from(min_x) + 1) as u32,
        h: (max_y - i64::from(min_y) + 1) as u32,
    };
    Ok(LayerMeasure {
        role: layer.role.clone(),
        bbox,
        centroid: [sum_x / sum_a, sum_y / sum_a],
        coverage,
        touches_edge: bbox.x == 0 || bbox.y == 0 || bbox.right() >= w || bbox.bottom() >= h,
    })
}

/// Dark-pixel runs inside a region: rows and columns holding at
/// least one pixel darker than `DARK_SHARE` of the region's median
/// opaque luminance (upstream's jaw/mouth ink mechanism).
fn dark_runs(img: &RgbaImage, region: Bbox) -> [u32; 2] {
    let lum = |x: u32, y: u32| -> f64 {
        let i = (y as usize * img.width as usize + x as usize) * 4;
        0.299 * f64::from(img.rgba[i])
            + 0.587 * f64::from(img.rgba[i + 1])
            + 0.114 * f64::from(img.rgba[i + 2])
    };
    let mut hist = [0u64; 256];
    let mut count = 0u64;
    for y in region.y..region.bottom() {
        for x in region.x..region.right() {
            let a = img.rgba[(y as usize * img.width as usize + x as usize) * 4 + 3];
            if a >= ALPHA_COVER {
                hist[(lum(x, y).round() as usize).min(255)] += 1;
                count += 1;
            }
        }
    }
    if count == 0 {
        return [0, 0];
    }
    let mut median = 0usize;
    let mut acc = 0u64;
    while median < 255 {
        acc += hist[median];
        if acc * 2 >= count {
            break;
        }
        median += 1;
    }
    let dark = DARK_SHARE * median as f64;
    let mut rows = 0u32;
    let mut cols = 0u32;
    for y in region.y..region.bottom() {
        let mut any = false;
        for x in region.x..region.right() {
            let a = img.rgba[(y as usize * img.width as usize + x as usize) * 4 + 3];
            if a >= ALPHA_COVER && lum(x, y) < dark {
                any = true;
                break;
            }
        }
        if any {
            rows += 1;
        }
    }
    for x in region.x..region.right() {
        let mut any = false;
        for y in region.y..region.bottom() {
            let a = img.rgba[(y as usize * img.width as usize + x as usize) * 4 + 3];
            if a >= ALPHA_COVER && lum(x, y) < dark {
                any = true;
                break;
            }
        }
        if any {
            cols += 1;
        }
    }
    [rows, cols]
}

/// Measure a layer set. Refusals are named: empty set, size
/// mismatch, zero-alpha layer, and every role-set violation from
/// [`check_roles`].
pub fn measure_layers(layers: &[LayerImage]) -> Result<MeasureReport, String> {
    if layers.is_empty() {
        return Err("layers: empty layer set (no layers given)".to_string());
    }
    let roles: Vec<&str> = layers.iter().map(|l| l.role.as_str()).collect();
    check_roles(&roles)?;
    let (cw, ch) = (layers[0].image.width, layers[0].image.height);
    if cw == 0 || ch == 0 {
        return Err("layers: canvas has a zero dimension".to_string());
    }
    for l in layers {
        if l.image.width != cw || l.image.height != ch {
            return Err(format!(
                "layers: layer \"{}\" is {}x{}, expected {cw}x{ch} (all layers share the first layer's canvas)",
                l.role, l.image.width, l.image.height
            ));
        }
        if l.image.rgba.len() != cw as usize * ch as usize * 4 {
            return Err(format!(
                "layers: layer \"{}\" has a malformed RGBA buffer",
                l.role
            ));
        }
    }
    let mut measured = Vec::with_capacity(layers.len());
    for l in layers {
        measured.push(measure_one(l)?);
    }
    let get = |role: &str| measured.iter().find(|m| m.role == role);
    let face = get("face").expect("required role checked");
    let eye_row = {
        let pair = |a: &str, b: &str| -> Option<f64> {
            match (get(a), get(b)) {
                (Some(x), Some(y)) => Some((x.bbox.centre().1 + y.bbox.centre().1) / 2.0),
                _ => None,
            }
        };
        pair("iris_L", "iris_R")
            .or_else(|| pair("eye_L", "eye_R"))
            .expect("required roles checked")
    };
    // Head span: the face layer's alpha extent across the eye-row
    // band. (Upstream spans the layers' opaque union; the estate
    // core set spans the face plate — named in the crate docs.)
    let face_img = &layers
        .iter()
        .find(|l| l.role == "face")
        .expect("checked")
        .image;
    let row_lo = (eye_row.round() as i64 - HEAD_BAND).max(0) as u32;
    let row_hi = ((eye_row.round() as i64 + HEAD_BAND).min(i64::from(ch) - 1)) as u32;
    let (mut left, mut right) = (cw, -1i64);
    for y in row_lo..=row_hi {
        for x in 0..cw {
            if face_img.rgba[(y as usize * cw as usize + x as usize) * 4 + 3] >= ALPHA_COVER {
                if x < left {
                    left = x;
                }
                if i64::from(x) > right {
                    right = i64::from(x);
                }
            }
        }
    }
    let head_half_width = if right > i64::from(left) {
        (right as f64 - f64::from(left) + 1.0) / 2.0
    } else {
        f64::from(face.bbox.w) / 2.0
    };

    let mut flags = Vec::new();
    for side in ["L", "R"] {
        if let (Some(iris), Some(eye)) = (get(&format!("iris_{side}")), get(&format!("eye_{side}")))
            && (iris.bbox.w > eye.bbox.w || iris.bbox.h > eye.bbox.h)
        {
            flags.push(format!(
                "iris_{side}: iris box {}x{} is the wrong size for its eye box {}x{} (iris larger than eye)",
                iris.bbox.w, iris.bbox.h, eye.bbox.w, eye.bbox.h
            ));
        }
    }
    for m in &measured {
        if m.touches_edge {
            flags.push(format!("{}: art touches the canvas edge (cropped)", m.role));
        }
    }

    let mouth_dark = if let Some(m) = get("mouth").or_else(|| get("mouth_inner")) {
        let img = &layers
            .iter()
            .find(|l| l.role == m.role)
            .expect("measured layer exists")
            .image;
        Some(dark_runs(img, m.bbox))
    } else {
        None
    };

    // Turn fit: full-turn feature shift as a fraction of head
    // half-width, clamped to the room the art leaves (the face
    // plate's edge / the far iris's room). The clamp is reported.
    let raw_x = 0.30 * head_half_width;
    let feature_right = ["eye_R", "iris_R", "nose", "mouth", "mouth_inner"]
        .iter()
        .filter_map(|r| get(r))
        .map(|m| m.bbox.right())
        .max()
        .unwrap_or(face.bbox.right());
    let feature_left = ["eye_L", "iris_L", "nose", "mouth", "mouth_inner"]
        .iter()
        .filter_map(|r| get(r))
        .map(|m| m.bbox.x)
        .min()
        .unwrap_or(face.bbox.x);
    let room_x = f64::from(face.bbox.right().saturating_sub(feature_right))
        .min(f64::from(feature_left.saturating_sub(face.bbox.x)));
    let turn_shift_x = raw_x.min(room_x.max(0.0));
    let raw_y = 0.18 * head_half_width;
    let mouth_bottom = get("mouth")
        .or_else(|| get("lip_lower"))
        .map(|m| m.bbox.bottom())
        .unwrap_or(face.bbox.bottom());
    let room_y = f64::from(face.bbox.bottom().saturating_sub(mouth_bottom));
    let turn_shift_y = raw_y.min(room_y.max(0.0));
    let turn_clamped = turn_shift_x < raw_x || turn_shift_y < raw_y;

    // Report in draw order for stable output.
    measured.sort_by_key(|m| {
        ROLE_ORDER
            .iter()
            .position(|r| *r == m.role)
            .unwrap_or(usize::MAX)
    });
    Ok(MeasureReport {
        canvas: [cw, ch],
        layers: measured,
        head_half_width,
        eye_row,
        mouth_dark,
        flags,
        turn_shift_x,
        turn_shift_y,
        turn_clamped,
    })
}
