//! The deterministic CPU cel rasterizer.
//!
//! One orthographic camera fitted to the subject's
//! bounding sphere, one key light with a light-depth
//! shadow pass, the inverted-hull outline, and the cel
//! law applied per pixel. Fixed iteration order, plain
//! `f32`, no parallelism: two renders of the same inputs
//! are byte-identical.
//!
//! Pass order (one shared depth buffer, closer wins,
//! first-drawn wins ties):
//!
//! 1. Light-depth pass: body triangles only, depth from
//!    the key. The outline hull is EXCLUDED — a hull in
//!    this pass is the named trap (the asset shadows
//!    itself into its deepest band).
//! 2. Hull pass: triangles expanded along their vertex
//!    normals by the outline width, back faces only, ink
//!    colour.
//! 3. Body pass: per-pixel interpolated normals shaded by
//!    the law; a texel the light-depth pass marks
//!    shadowed falls to the deep band by hard step.

use image::ImageEncoder as _;
use sha2::{Digest, Sha256};

use crate::cel_error::{CelResult, err};
use crate::law;
use crate::scene::{CelScene, add, cross, dot, normalize, scale, sub};
use crate::spec::CelSpec;

/// The spec/scene gain-measurement tolerance: the spec's
/// stated raw maximum must sit within this of the scene's
/// measured vertex maximum, or the render refuses (the
/// gain discipline, enforced as data).
pub const RAW_MAX_TOLERANCE: f32 = 0.03;

/// Shadow bias, as a fraction of the subject's bounding
/// diameter, in world units along the key direction.
pub const SHADOW_BIAS_FRACTION: f32 = 0.0015;

/// Render switches. The defaults are the shipping route;
/// the non-default arms exist for the gate's own tests
/// (the hull comparison and the trap's planted control)
/// and are named as such wherever they are used.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderOptions {
    /// Draw the inverted-hull outline (default true).
    pub hull: bool,
    /// Force hull geometry INTO the light-depth pass
    /// (default false). This is the trap, planted: tests
    /// use it to prove the trap metric can see the
    /// collapse it guards against. No shipping surface
    /// sets it.
    pub hull_in_shadow_pass: bool,
}

impl Default for RenderOptions {
    fn default() -> Self {
        RenderOptions {
            hull: true,
            hull_in_shadow_pass: false,
        }
    }
}

/// One rendered frame: RGBA8, row-major, no padding.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CelFrame {
    /// Frame width in pixels.
    pub width: u32,
    /// Frame height in pixels.
    pub height: u32,
    /// RGBA8 bytes, row-major.
    pub rgba: Vec<u8>,
}

impl CelFrame {
    /// The frame hash: lowercase hex SHA-256 of the RGBA8
    /// bytes (the `lumen-render` convention).
    pub fn sha256_hex(&self) -> String {
        let digest = Sha256::digest(&self.rgba);
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    /// One pixel's RGBA bytes.
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = ((y * self.width + x) * 4) as usize;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }

    /// The frame as PNG bytes.
    pub fn to_png(&self) -> CelResult<Vec<u8>> {
        let img = image::RgbaImage::from_raw(self.width, self.height, self.rgba.clone())
            .expect("frame buffer matches its dimensions");
        let mut bytes = Vec::new();
        let mut cursor = std::io::Cursor::new(&mut bytes);
        image::codecs::png::PngEncoder::new(&mut cursor)
            .write_image(
                &img,
                self.width,
                self.height,
                image::ExtendedColorType::Rgba8,
            )
            .map_err(|e| err("LMN-CEL-203", format!("frame PNG encode failed: {e}")))?;
        Ok(bytes)
    }
}

/// A vertex prepared for one projection: screen position
/// in row-space pixels, depth toward the viewer, and the
/// shading inputs (world position, stored normal).
struct Prepared {
    sx: f32,
    sy: f32,
    depth: f32,
    world: [f32; 3],
    normal: [f32; 3],
}

/// Twice the signed area of a triangle in row-space pixel
/// coordinates (the edge-function convention of
/// [`raster`]).
fn edge(ax: f32, ay: f32, bx: f32, by: f32, px: f32, py: f32) -> f32 {
    (px - ax) * (by - ay) - (py - ay) * (bx - ax)
}

/// Rasterizes one prepared triangle over the frame,
/// calling `shade` per covered pixel centre with the
/// barycentric weights. `area_sign` gates the winding:
/// 0 = either winding (body), negative = only triangles
/// whose row-space signed area is negative (the hull's
/// back faces — see the module docs of the seat record).
fn raster(
    width: u32,
    height: u32,
    tri: [&Prepared; 3],
    area_sign: i32,
    shade: &mut impl FnMut(u32, u32, [f32; 3]),
) {
    let area = edge(
        tri[0].sx, tri[0].sy, tri[1].sx, tri[1].sy, tri[2].sx, tri[2].sy,
    );
    if area == 0.0 {
        return;
    }
    if area_sign < 0 && area >= 0.0 {
        return;
    }
    if area_sign > 0 && area <= 0.0 {
        return;
    }
    let min_x = tri[0].sx.min(tri[1].sx).min(tri[2].sx);
    let max_x = tri[0].sx.max(tri[1].sx).max(tri[2].sx);
    let min_y = tri[0].sy.min(tri[1].sy).min(tri[2].sy);
    let max_y = tri[0].sy.max(tri[1].sy).max(tri[2].sy);
    let x0 = (min_x.floor() as i64).max(0);
    let x1 = (max_x.ceil() as i64).min(i64::from(width));
    let y0 = (min_y.floor() as i64).max(0);
    let y1 = (max_y.ceil() as i64).min(i64::from(height));
    for py in y0..y1 {
        for px in x0..x1 {
            let cx = px as f32 + 0.5;
            let cy = py as f32 + 0.5;
            let w0 = edge(tri[1].sx, tri[1].sy, tri[2].sx, tri[2].sy, cx, cy) / area;
            let w1 = edge(tri[2].sx, tri[2].sy, tri[0].sx, tri[0].sy, cx, cy) / area;
            let w2 = edge(tri[0].sx, tri[0].sy, tri[1].sx, tri[1].sy, cx, cy) / area;
            if w0 >= 0.0 && w1 >= 0.0 && w2 >= 0.0 {
                shade(px as u32, py as u32, [w0, w1, w2]);
            }
        }
    }
}

fn interp3(a: [f32; 3], b: [f32; 3], c: [f32; 3], w: [f32; 3]) -> [f32; 3] {
    [
        a[0] * w[0] + b[0] * w[1] + c[0] * w[2],
        a[1] * w[0] + b[1] * w[1] + c[1] * w[2],
        a[2] * w[0] + b[2] * w[1] + c[2] * w[2],
    ]
}

fn interp1(a: f32, b: f32, c: f32, w: [f32; 3]) -> f32 {
    a * w[0] + b * w[1] + c * w[2]
}

/// Renders the scene under the spec. Both documents are
/// validated at entry — an invalid spec or scene is a
/// typed refusal, never a render — and the spec's stated
/// raw maximum is checked against the scene's measured
/// vertex maximum (the gain discipline).
pub fn render(scene: &CelScene, spec: &CelSpec, options: &RenderOptions) -> CelResult<CelFrame> {
    spec.validate()?;
    scene.validate(spec.materials.len())?;

    let key = normalize(scene.key_direction);
    let measured = scene.measured_raw_max();
    if (spec.raw_max - measured).abs() > RAW_MAX_TOLERANCE {
        return Err(err(
            "LMN-CEL-201",
            format!(
                "spec raw_max {} disagrees with the scene's measured vertex maximum {} by more than {} — re-measure the rig and re-derive the gain",
                spec.raw_max, measured, RAW_MAX_TOLERANCE
            ),
        ));
    }

    let (centre, radius) = scene.bounding_sphere();
    if radius <= 0.0 {
        return Err(err(
            "LMN-CEL-202",
            "the scene's bounding sphere is degenerate (all vertices coincide)",
        ));
    }
    let width = scene.width;
    let height = scene.height;
    let npix = (width * height) as usize;

    // Camera basis: right and up in world space; the view
    // direction points from the subject toward the camera.
    let view = normalize(scene.view_direction);
    let right = normalize(cross(scene.up, view));
    let upv = cross(view, right);
    let wpp = 2.0 * radius * scene.fit_margin / width.min(height) as f32;
    let project = |p: [f32; 3], n: [f32; 3]| -> Prepared {
        let rel = sub(p, centre);
        Prepared {
            sx: width as f32 * 0.5 + dot(rel, right) / wpp,
            sy: height as f32 * 0.5 - dot(rel, upv) / wpp,
            depth: dot(rel, view),
            world: p,
            normal: n,
        }
    };

    // Light basis and viewport, same fit as the camera's.
    let world_up = if dot(key, [0.0, 1.0, 0.0]).abs() > 0.999 {
        [1.0, 0.0, 0.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let lright = normalize(cross(world_up, key));
    let lup = cross(key, lright);
    let light_xy = |p: [f32; 3]| -> (f32, f32, f32) {
        let rel = sub(p, centre);
        (
            width as f32 * 0.5 + dot(rel, lright) / wpp,
            height as f32 * 0.5 - dot(rel, lup) / wpp,
            dot(rel, key),
        )
    };

    // Pass 1 — light depth over body triangles (plus the
    // hull, only when the trap is planted by a test).
    let mut shadow = vec![f32::NEG_INFINITY; npix];
    let hull_width = spec
        .outline
        .map(|o| o.width_pct * 0.01 * scene.subject_height)
        .unwrap_or(0.0);
    let draw_light = |verts: &[[f32; 3]], shadow: &mut Vec<f32>| {
        for t in &scene.triangles {
            let pts: Vec<(f32, f32, f32)> =
                t.iter().map(|&ix| light_xy(verts[ix as usize])).collect();
            let prep: Vec<Prepared> = pts
                .iter()
                .map(|&(sx, sy, d)| Prepared {
                    sx,
                    sy,
                    depth: d,
                    world: [0.0; 3],
                    normal: [0.0; 3],
                })
                .collect();
            let tri = [&prep[0], &prep[1], &prep[2]];
            raster(width, height, tri, 0, &mut |px, py, w| {
                let d = interp1(pts[0].2, pts[1].2, pts[2].2, w);
                let cell = &mut shadow[(py * width + px) as usize];
                if d > *cell {
                    *cell = d;
                }
            });
        }
    };
    draw_light(&scene.vertices, &mut shadow);
    if options.hull_in_shadow_pass && spec.outline.is_some() {
        let expanded: Vec<[f32; 3]> = scene
            .vertices
            .iter()
            .zip(&scene.normals)
            .map(|(v, n)| add(*v, scale(normalize(*n), hull_width)))
            .collect();
        draw_light(&expanded, &mut shadow);
    }
    let shadow_bias = SHADOW_BIAS_FRACTION * 2.0 * radius;

    // Frame state: background everywhere, depth cleared.
    let bg = law::colour_bytes(scene.background);
    let mut rgba = vec![0u8; npix * 4];
    for i in 0..npix {
        rgba[i * 4] = bg[0];
        rgba[i * 4 + 1] = bg[1];
        rgba[i * 4 + 2] = bg[2];
        rgba[i * 4 + 3] = 255;
    }
    let mut zbuf = vec![f32::NEG_INFINITY; npix];

    // Pass 2 — the inverted hull: expanded along normals,
    // back faces only (row-space signed area negative —
    // the winding convention established in the seat
    // record), ink colour.
    if options.hull
        && let Some(outline) = &spec.outline
    {
        let ink = law::colour_bytes(outline.ink);
        let expanded: Vec<[f32; 3]> = scene
            .vertices
            .iter()
            .zip(&scene.normals)
            .map(|(v, n)| add(*v, scale(normalize(*n), hull_width)))
            .collect();
        for t in &scene.triangles {
            let prep: Vec<Prepared> = t
                .iter()
                .map(|&ix| {
                    let v = expanded[ix as usize];
                    project(v, scene.normals[ix as usize])
                })
                .collect();
            let tri = [&prep[0], &prep[1], &prep[2]];
            raster(width, height, tri, -1, &mut |px, py, w| {
                let d = interp1(prep[0].depth, prep[1].depth, prep[2].depth, w);
                let idx = (py * width + px) as usize;
                if d > zbuf[idx] {
                    zbuf[idx] = d;
                    rgba[idx * 4] = ink[0];
                    rgba[idx * 4 + 1] = ink[1];
                    rgba[idx * 4 + 2] = ink[2];
                    rgba[idx * 4 + 3] = 255;
                }
            });
        }
    }

    // Pass 3 — the body, shaded by the law.
    let half = normalize(add(key, view));
    for (ti, t) in scene.triangles.iter().enumerate() {
        let material = scene.tri_materials[ti] as usize;
        let prep: Vec<Prepared> = t
            .iter()
            .map(|&ix| project(scene.vertices[ix as usize], scene.normals[ix as usize]))
            .collect();
        let tri = [&prep[0], &prep[1], &prep[2]];
        raster(width, height, tri, 0, &mut |px, py, w| {
            let d = interp1(prep[0].depth, prep[1].depth, prep[2].depth, w);
            let idx = (py * width + px) as usize;
            if d <= zbuf[idx] {
                return;
            }
            let n = normalize(interp3(prep[0].normal, prep[1].normal, prep[2].normal, w));
            let world = interp3(prep[0].world, prep[1].world, prep[2].world, w);
            let ndl = dot(n, key);
            let raw = ndl.max(0.0).max(scene.ambient_floor);
            // Shadow: the texel's own light-space depth
            // against the light-depth pass, hard step.
            let (lx, ly, ld) = light_xy(world);
            let shadowed = if lx >= 0.0 && ly >= 0.0 && lx < width as f32 && ly < height as f32 {
                let cell = shadow[(ly as u32 * width + lx as u32) as usize];
                cell != f32::NEG_INFINITY && ld < cell - shadow_bias
            } else {
                false
            };
            let band = if shadowed {
                0
            } else {
                law::quantise(raw * spec.gain, &spec.thresholds)
            };
            let mut colour = spec.band_colour(material, band);
            // Spec band, then rim band — each a single hard
            // shape; spec takes precedence (crate docs).
            let ndv = dot(n, view).clamp(0.0, 1.0);
            let mut overridden = false;
            if let (Some(threshold), Some(spec_colour)) =
                (spec.spec_threshold, spec.spec_colour(material))
            {
                let term = law::spec_power(dot(n, half).max(0.0));
                if term >= threshold {
                    colour = spec_colour;
                    overridden = true;
                }
            }
            if !overridden
                && let (Some(threshold), Some(rim_colour)) =
                    (spec.rim_threshold, spec.rim_colour(material))
                && 1.0 - ndv >= threshold
            {
                colour = rim_colour;
            }
            let bytes = law::colour_bytes(colour);
            zbuf[idx] = d;
            rgba[idx * 4] = bytes[0];
            rgba[idx * 4 + 1] = bytes[1];
            rgba[idx * 4 + 2] = bytes[2];
            rgba[idx * 4 + 3] = 255;
        });
    }

    Ok(CelFrame {
        width,
        height,
        rgba,
    })
}

/// The share of subject pixels (pixels differing from the
/// background) that carry a LIT band colour of any
/// material — the trap test's metric. A hull that shadows
/// its asset, or overdrawing that buries the subject,
/// collapses this share.
pub fn lit_share(frame: &CelFrame, spec: &CelSpec, background: [f32; 3]) -> f32 {
    let bg = law::colour_bytes(background);
    let top = spec.band_count() - 1;
    let mut lit_colours: Vec<[u8; 3]> = Vec::new();
    for m in 0..spec.materials.len() {
        lit_colours.push(law::colour_bytes(spec.band_colour(m, top)));
    }
    let mut subject = 0usize;
    let mut lit = 0usize;
    for px in frame.rgba.as_chunks::<4>().0 {
        let rgb = [px[0], px[1], px[2]];
        if rgb != bg {
            subject += 1;
            if lit_colours.contains(&rgb) {
                lit += 1;
            }
        }
    }
    if subject == 0 {
        0.0
    } else {
        lit as f32 / subject as f32
    }
}
