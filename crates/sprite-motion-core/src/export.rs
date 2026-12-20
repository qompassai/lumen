//! Sprite-sheet + atlas export. (SPEC-EXPORT §§1–5.)
//!
//! One shared fit, scale, and pivot covers the whole project: the fit
//! box is probed by rendering every frame of every project clip at
//! 256×256 and unioning the alpha bounds, with the reference's
//! asymmetric −131/+125... −131/−125 bias constants reproduced
//! exactly (they centre the box on the render centre with a −3/+3 px
//! bias; changing them shifts every pivot by up to 3 px).
//!
//! Determinism (D-1397): PNG bytes come from this crate's own encoder
//! and ZIP entries are stored with a fixed 1980-01-01 timestamp, so
//! the same project always produces the same ZIP bytes. Two stated
//! divergences from the browser reference, both forced by
//! determinism: the `pixel: false` supersample downscale is a defined
//! 2×2 box average (browser `drawImage` smoothing is
//! implementation-defined), and ZIP header fields are the estate's own
//! (entry set, order, and stored compression are the contract).

use crate::geom::Point;
use crate::image::{Image, crc32, encode_png};
use crate::json::{self, Value};
use crate::pose::{Clip, frame};
use crate::render::render_frame;
use crate::rig::{RigData, js_round};
use crate::{CoreError, CoreResult};

/// Sheet layout: one row per clip, or a fixed-column grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Rows,
    Grid,
}

/// What the export ZIP contains.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportType {
    /// Sheet + per-frame PNGs + atlas.
    All,
    /// Sheet + atlas (atlas filenames still name the absent frames).
    Sheet,
    /// Per-frame PNGs + atlas, no sheet.
    Frames,
}

/// Export settings (SPEC-EXPORT §1). `w`/`h` are the inner frame
/// size in px (UI range 8..=2048); `padding` is the transparent border
/// on every side of every sheet cell (0..=128); `pixel` renders at 1×
/// when true, 2× supersampled when false; `columns` is the grid
/// layout's requested column count.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Settings {
    pub w: usize,
    pub h: usize,
    pub padding: usize,
    pub pixel: bool,
    pub columns: usize,
    pub layout: Layout,
    pub export_type: ExportType,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            w: 128,
            h: 128,
            padding: 0,
            pixel: true,
            columns: 8,
            layout: Layout::Rows,
            export_type: ExportType::All,
        }
    }
}

/// Sanitise a name for file paths: every maximal run of characters
/// that are not Unicode letters, numbers, `.`, `_`, `-` collapses to
/// one `_`; leading dots are stripped; an empty result becomes
/// `"clip"`.
pub fn safe_name(name: &str) -> String {
    let mut out = String::new();
    let mut in_run = false;
    for ch in name.chars() {
        if ch.is_alphanumeric() || matches!(ch, '.' | '_' | '-') {
            out.push(ch);
            in_run = false;
        } else if !in_run {
            out.push('_');
            in_run = true;
        }
    }
    let stripped = out.trim_start_matches('.');
    if stripped.is_empty() {
        "clip".to_string()
    } else {
        stripped.to_string()
    }
}

/// Sheet geometry for a clip set under settings `s`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Measure {
    pub count: usize,
    pub cols: usize,
    pub rows: usize,
    pub width: usize,
    pub height: usize,
}

/// Compute the sheet size: rows layout uses one row per clip and as
/// many columns as the longest clip; grid uses
/// `min(count, columns)` columns and wraps.
pub fn measure(clips: &[Clip], s: &Settings) -> Measure {
    let lengths: Vec<usize> = clips.iter().map(|c| c.end - c.start + 1).collect();
    let count: usize = lengths.iter().sum();
    let (cols, rows) = match s.layout {
        Layout::Grid => {
            let cols = count.min(s.columns.max(1));
            (cols, if cols == 0 { 0 } else { count.div_ceil(cols) })
        }
        Layout::Rows => (lengths.iter().copied().max().unwrap_or(0), clips.len()),
    };
    Measure {
        count,
        cols,
        rows,
        width: (s.w + 2 * s.padding) * cols,
        height: (s.h + 2 * s.padding) * rows,
    }
}

/// The shared fit box (probe coordinates, bias included).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FitBox {
    pub l: f64,
    pub r: f64,
    pub t: f64,
    pub b: f64,
}

/// Probe one clip set's fit box: render every frame in every clip's
/// trim range at 256×256, scale `92 / rig.height`, centred at
/// (128, 128), and union the non-transparent alpha bounds.
pub fn fit(rig: &RigData, clips: &[Clip]) -> CoreResult<FitBox> {
    if rig.animal {
        return Err(CoreError::Export(
            "animal rigs have no mesh render path for export".to_string(),
        ));
    }
    let (mut l, mut r, mut t, mut b) = (128i64, 128i64, 128i64, 128i64);
    for c in clips {
        for i in c.start..=c.end {
            let pose = frame(c, i as i64);
            let (probe, _) = render_frame(rig, &pose, 256, 256, 92.0 / rig.height, 128.0, 128.0);
            for y in 0..256 {
                for x in 0..256 {
                    if probe.alpha(x, y) != 0 {
                        l = l.min(x as i64);
                        r = r.max(x as i64);
                        t = t.min(y as i64);
                        b = b.max(y as i64);
                    }
                }
            }
        }
    }
    Ok(FitBox {
        l: (l - 131) as f64,
        r: (r - 125) as f64,
        t: (t - 131) as f64,
        b: (b - 125) as f64,
    })
}

/// The project fit: the union of the per-clip fit boxes. Subset
/// exports reuse the full project's bounds, so a clip keeps its
/// alignment with the clips that are not being exported.
pub fn project_fit(rig: &RigData, clips: &[Clip]) -> CoreResult<FitBox> {
    let mut union: Option<FitBox> = None;
    for c in clips {
        let one = fit(rig, std::slice::from_ref(c))?;
        union = Some(match union {
            None => one,
            Some(u) => FitBox {
                l: u.l.min(one.l),
                r: u.r.max(one.r),
                t: u.t.min(one.t),
                b: u.b.max(one.b),
            },
        });
    }
    Ok(union.unwrap_or(FitBox {
        l: -3.0,
        r: 3.0,
        t: -3.0,
        b: 3.0,
    }))
}

/// Frame geometry from a fit box: the letter-box ratio, the integer
/// pivot (origin) inside the frame, and the render scale.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Geometry {
    pub ox: i64,
    pub oy: i64,
    pub scale: f64,
}

/// Compute the geometry for frame size `w`×`h`.
pub fn geometry(w: usize, h: usize, fit_box: &FitBox, rig_height: f64) -> Geometry {
    let ratio = (w as f64 / (fit_box.r - fit_box.l)).min(h as f64 / (fit_box.b - fit_box.t));
    let ox = js_round((w as f64 - (fit_box.l + fit_box.r) * ratio) * 0.5);
    let oy = js_round((h as f64 - (fit_box.t + fit_box.b) * ratio) * 0.5);
    Geometry {
        ox,
        oy,
        scale: ratio * 92.0 / rig_height,
    }
}

/// Render one export frame at the settings' size. With
/// `pixel: false` the frame is rendered at 2× and reduced with a 2×2
/// box average (the estate's deterministic downscale rule).
pub fn render_export_frame(
    rig: &RigData,
    pose: &crate::pose::Pose,
    s: &Settings,
    geo: &Geometry,
) -> Image {
    if s.pixel {
        let (image, _) = render_frame(rig, pose, s.w, s.h, geo.scale, geo.ox as f64, geo.oy as f64);
        image
    } else {
        let (big, _) = render_frame(
            rig,
            pose,
            s.w * 2,
            s.h * 2,
            geo.scale * 2.0,
            geo.ox as f64 * 2.0,
            geo.oy as f64 * 2.0,
        );
        downscale_half(&big)
    }
}

/// Halve an image by 2×2 box averaging (per channel, rounded half up).
pub fn downscale_half(src: &Image) -> Image {
    assert!(
        src.width % 2 == 0 && src.height % 2 == 0,
        "downscale requires even dimensions"
    );
    let mut out = Image::new(src.width / 2, src.height / 2);
    for y in 0..out.height {
        for x in 0..out.width {
            for ch in 0..4 {
                let sum = [0usize, 1, 2, 3]
                    .iter()
                    .map(|&k| {
                        let sx = 2 * x + (k % 2);
                        let sy = 2 * y + (k / 2);
                        src.data[(sy * src.width + sx) * 4 + ch] as u32
                    })
                    .sum::<u32>();
                out.data[(y * out.width + x) * 4 + ch] = ((sum + 2) / 4) as u8;
            }
        }
    }
    out
}

/// One atlas `frames[]` entry (also the per-frame record of the export).
#[derive(Debug, Clone, PartialEq)]
pub struct FrameEntry {
    pub filename: String,
    pub x: usize,
    pub y: usize,
    pub w: usize,
    pub h: usize,
    pub duration: i64,
    pub tag: String,
}

/// One atlas `meta.frameTags[]` entry.
#[derive(Debug, Clone, PartialEq)]
pub struct FrameTag {
    pub name: String,
    pub from: usize,
    pub to: usize,
    pub fps: f64,
}

/// The result of a pack: the ordered ZIP entries, the ZIP bytes, the
/// atlas document, the sheet (when packed), and the metadata the
/// receipt surface shows.
#[derive(Debug, Clone)]
pub struct Export {
    pub files: Vec<(String, Vec<u8>)>,
    pub zip: Vec<u8>,
    pub zip_name: String,
    pub atlas_json: String,
    pub sheet: Option<Image>,
    pub frames: Vec<FrameEntry>,
    pub tags: Vec<FrameTag>,
    pub pivot: Point,
    pub measure: Measure,
}

/// Pack an export. `clips` are packed; `all_clips` (the full project)
/// determines the shared fit. `project` names the ZIP; `character` is
/// the rig/character name written to `meta.character`.
pub fn pack(
    rig: &RigData,
    clips: &[Clip],
    all_clips: &[Clip],
    project: &str,
    character: &str,
    s: &Settings,
) -> CoreResult<Export> {
    if clips.is_empty() {
        return Err(CoreError::Export("no clips to export".to_string()));
    }
    let m = measure(clips, s);
    if s.export_type != ExportType::Frames
        && (m.width > 16384 || m.height > 16384 || m.width * m.height > 50_000_000)
    {
        return Err(CoreError::Export(
            "Sheet too large. Reduce dimensions, change the grid or export individual frames."
                .to_string(),
        ));
    }
    if s.export_type != ExportType::Sheet && m.count * s.w * s.h > 180_000_000 {
        return Err(CoreError::Export(
            "Reduce the frame dimensions or select fewer clips for this ZIP.".to_string(),
        ));
    }
    let fit_box = project_fit(rig, all_clips)?;
    let geo = geometry(s.w, s.h, &fit_box, rig.height);
    let has_sheet = s.export_type != ExportType::Frames;
    let mut sheet = if has_sheet {
        Some(Image::new(m.width, m.height))
    } else {
        None
    };
    let mut files: Vec<(String, Vec<u8>)> = Vec::new();
    let mut frames: Vec<FrameEntry> = Vec::new();
    let mut tags: Vec<FrameTag> = Vec::new();
    let mut index = 0usize;
    for (row, c) in clips.iter().enumerate() {
        let from = index;
        for i in c.start..=c.end {
            let (pos, line) = match s.layout {
                Layout::Rows => (i - c.start, row),
                Layout::Grid => (index % m.cols, index / m.cols),
            };
            let x = pos * (s.w + 2 * s.padding) + s.padding;
            let y = line * (s.h + 2 * s.padding) + s.padding;
            let pose = frame(c, i as i64);
            let image = render_export_frame(rig, &pose, s, &geo);
            if let Some(sheet_image) = &mut sheet {
                sheet_image.blit(&image, 0, 0, s.w, s.h, x, y);
            }
            let filename = format!(
                "frames/{:02}_{}/{:04}.png",
                row + 1,
                safe_name(&c.name),
                i - c.start + 1
            );
            if s.export_type != ExportType::Sheet {
                files.push((filename.clone(), encode_png(&image)));
            }
            frames.push(FrameEntry {
                filename,
                x: if has_sheet { x } else { 0 },
                y: if has_sheet { y } else { 0 },
                w: s.w,
                h: s.h,
                duration: js_round(1000.0 / c.fps),
                tag: c.name.clone(),
            });
            index += 1;
        }
        tags.push(FrameTag {
            name: c.name.clone(),
            from,
            to: index - 1,
            fps: c.fps,
        });
    }
    if let Some(sheet_image) = &sheet {
        files.push(("spritesheet.png".to_string(), encode_png(sheet_image)));
    }
    let atlas = atlas_value(&frames, &tags, s, character, has_sheet, &m, &geo);
    let atlas_json = json::write_pretty(&atlas);
    files.push(("atlas.json".to_string(), atlas_json.clone().into_bytes()));
    let zip = zip_store(&files);
    Ok(Export {
        files,
        zip,
        zip_name: format!("{}.zip", safe_name(project)),
        atlas_json,
        sheet,
        frames,
        tags,
        pivot: Point::new(geo.ox as f64, geo.oy as f64),
        measure: m,
    })
}

/// Build the atlas document value with the reference's exact key set
/// and key order (SPEC-EXPORT §3).
fn atlas_value(
    frames: &[FrameEntry],
    tags: &[FrameTag],
    s: &Settings,
    character: &str,
    has_sheet: bool,
    m: &Measure,
    geo: &Geometry,
) -> Value {
    let frames_value = Value::Arr(
        frames
            .iter()
            .map(|f| {
                Value::Obj(vec![
                    ("filename".to_string(), Value::Str(f.filename.clone())),
                    (
                        "frame".to_string(),
                        Value::Obj(vec![
                            ("x".to_string(), Value::Num(f.x as f64)),
                            ("y".to_string(), Value::Num(f.y as f64)),
                            ("w".to_string(), Value::Num(f.w as f64)),
                            ("h".to_string(), Value::Num(f.h as f64)),
                        ]),
                    ),
                    ("duration".to_string(), Value::Num(f.duration as f64)),
                    ("tag".to_string(), Value::Str(f.tag.clone())),
                ])
            })
            .collect(),
    );
    let size = if has_sheet {
        (m.width, m.height)
    } else {
        (s.w, s.h)
    };
    Value::Obj(vec![
        ("frames".to_string(), frames_value),
        (
            "meta".to_string(),
            Value::Obj(vec![
                ("app".to_string(), Value::Str("OpenSprite".to_string())),
                (
                    "frameSize".to_string(),
                    Value::Obj(vec![
                        ("w".to_string(), Value::Num(s.w as f64)),
                        ("h".to_string(), Value::Num(s.h as f64)),
                    ]),
                ),
                ("character".to_string(), Value::Str(character.to_string())),
                (
                    "image".to_string(),
                    if has_sheet {
                        Value::Str("spritesheet.png".to_string())
                    } else {
                        Value::Null
                    },
                ),
                (
                    "size".to_string(),
                    Value::Obj(vec![
                        ("w".to_string(), Value::Num(size.0 as f64)),
                        ("h".to_string(), Value::Num(size.1 as f64)),
                    ]),
                ),
                (
                    "pivot".to_string(),
                    Value::Obj(vec![
                        ("x".to_string(), Value::Num(geo.ox as f64)),
                        ("y".to_string(), Value::Num(geo.oy as f64)),
                    ]),
                ),
                (
                    "padding".to_string(),
                    Value::Num(if has_sheet { s.padding } else { 0 } as f64),
                ),
                (
                    "frameTags".to_string(),
                    Value::Arr(
                        tags.iter()
                            .map(|t| {
                                Value::Obj(vec![
                                    ("name".to_string(), Value::Str(t.name.clone())),
                                    ("from".to_string(), Value::Num(t.from as f64)),
                                    ("to".to_string(), Value::Num(t.to as f64)),
                                    ("fps".to_string(), Value::Num(t.fps)),
                                    ("direction".to_string(), Value::Str("forward".to_string())),
                                ])
                            })
                            .collect(),
                    ),
                ),
            ]),
        ),
    ])
}

/// Write a stored (uncompressed) ZIP archive with a fixed
/// 1980-01-01 entry timestamp, so identical inputs give identical
/// bytes. Entry order is the input order; no directory entries.
pub fn zip_store(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out: Vec<u8> = Vec::new();
    let mut central: Vec<u8> = Vec::new();
    for (name, data) in files {
        let offset = out.len() as u32;
        let crc = crc32(data);
        let name_bytes = name.as_bytes();
        // Local file header.
        out.extend_from_slice(&0x04034b50u32.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0x0800u16.to_le_bytes()); // UTF-8 names
        out.extend_from_slice(&0u16.to_le_bytes()); // method: stored
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x21u16.to_le_bytes()); // mod date: 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(data.len() as u32).to_le_bytes());
        out.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra length
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(data);
        // Central directory entry.
        central.extend_from_slice(&0x02014b50u32.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0x0800u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x21u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(data.len() as u32).to_le_bytes());
        central.extend_from_slice(&(name_bytes.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name_bytes);
    }
    let central_offset = out.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&0x06054b50u32.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(files.len() as u16).to_le_bytes());
    out.extend_from_slice(&(central.len() as u32).to_le_bytes());
    out.extend_from_slice(&central_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}
