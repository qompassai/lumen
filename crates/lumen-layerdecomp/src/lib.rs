//! `lumen-layerdecomp` — the authored decomposition compiler.
//!
//! One finished character still (PNG) plus one authored
//! decomposition spec (`decomp-spec/1`, see [`spec`]) compiles to a
//! `layerset/1` package: per-layer cropped RGBA whose pixels carry
//! per-pixel provenance, per-layer grid meshes with atlas UVs, a
//! packed texture atlas, a rest recomposite, and a measured
//! verification report.
//!
//! The honesty backbone: a layer's authored footprint is its FULL
//! intended extent, including parts hidden under neighbours. The
//! compiler computes each layer's *observed region* — footprint
//! minus the opaque footprints of every layer above it in draw
//! order. Only observed pixels are source pixels. Everything else
//! in the footprint is a completion region: unobserved by
//! definition, and any pixel later placed there is invented — the
//! package says so per pixel, forever.
//!
//! Completion is a separate, explicit, fail-closed stage
//! ([`completion`]): `compile` never calls any image route.
//! Identity layers and identity zones receive no route-completed
//! and no extension pixels, ever; their unobserved pixels ship
//! transparent and counted as `incomplete`.
//!
//! This crate links nothing from `lumen-live2d`. The consumer
//! export ([`export`]) emits the flat-rig spec JSON *as data*
//! (validated against a mirror of the consumer's own rules) plus
//! the atlas PNGs the consumer's writer expects to find.

pub mod cmd;
pub mod compile;
pub mod completion;
pub mod export;
pub mod import;
pub mod spec;

use sha2::{Digest, Sha256};

/// The decomposition spec format tag (`decomp-spec/1`).
pub const SPEC_FORMAT: &str = "estate-layer-decomp/1";
/// The compiled package format tag.
pub const PACKAGE_FORMAT: &str = "layerset/1";

/// Provenance map value: transparent / no claim.
pub const PROV_NONE: u8 = 0;
/// Provenance map value: pixel copied from the source still.
pub const PROV_SOURCE: u8 = 1;
/// Provenance map value: deterministic local extension fill.
pub const PROV_EXTENSION: u8 = 2;
/// Provenance map value: pixel taken from a completion route return.
pub const PROV_ROUTE: u8 = 3;

/// A named refusal. Every failure this crate reports carries a
/// stable machine-readable name; surfaces print it verbatim.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("{0}")]
    Named(&'static str, String),
}

impl Error {
    pub fn named(name: &'static str, msg: impl Into<String>) -> Self {
        Error::Named(name, msg.into())
    }
    /// The stable refusal name (e.g. `UNCLAIMED_SOURCE_PIXEL`).
    pub fn name(&self) -> &'static str {
        match self {
            Error::Named(n, _) => n,
        }
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn io_err(ctx: &str, e: std::io::Error) -> Error {
    Error::named("IO_ERROR", format!("{ctx}: {e}"))
}

pub fn json_err(ctx: &str, e: serde_json::Error) -> Error {
    Error::named("JSON_ERROR", format!("{ctx}: {e}"))
}

/// SHA-256 of a byte slice, lowercase hex.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    let digest = h.finalize();
    let mut out = String::with_capacity(64);
    for b in digest {
        out.push_str(&format!("{b:02x}"));
    }
    out
}

/// An RGBA image, straight (non-premultiplied) alpha, row-major.
#[derive(Clone, Debug, PartialEq)]
pub struct Img {
    pub w: u32,
    pub h: u32,
    /// `w*h*4` bytes, RGBA per pixel.
    pub px: Vec<u8>,
}

impl Img {
    pub fn new(w: u32, h: u32) -> Self {
        Img {
            w,
            h,
            px: vec![0; (w * h * 4) as usize],
        }
    }

    pub fn load(path: &std::path::Path) -> Result<Img> {
        let dyn_img = image::open(path)
            .map_err(|e| Error::named("IMAGE_LOAD_FAILED", format!("{}: {e}", path.display())))?;
        let rgba = dyn_img.to_rgba8();
        let (w, h) = rgba.dimensions();
        Ok(Img {
            w,
            h,
            px: rgba.into_raw(),
        })
    }

    pub fn save(&self, path: &std::path::Path) -> Result<()> {
        let buf = image::RgbaImage::from_raw(self.w, self.h, self.px.clone()).ok_or_else(|| {
            Error::named(
                "IMAGE_SAVE_FAILED",
                format!("{}: bad buffer", path.display()),
            )
        })?;
        buf.save(path)
            .map_err(|e| Error::named("IMAGE_SAVE_FAILED", format!("{}: {e}", path.display())))
    }

    #[inline]
    pub fn idx(&self, x: u32, y: u32) -> usize {
        ((y * self.w + x) * 4) as usize
    }

    #[inline]
    pub fn get(&self, x: u32, y: u32) -> [u8; 4] {
        let i = self.idx(x, y);
        [self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]]
    }

    #[inline]
    pub fn set(&mut self, x: u32, y: u32, v: [u8; 4]) {
        let i = self.idx(x, y);
        self.px[i..i + 4].copy_from_slice(&v);
    }

    /// Crop a rectangle (must be inside the image).
    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Img {
        let mut out = Img::new(w, h);
        for row in 0..h {
            let src = self.idx(x, y + row);
            let dst = out.idx(0, row);
            out.px[dst..dst + (w * 4) as usize]
                .copy_from_slice(&self.px[src..src + (w * 4) as usize]);
        }
        out
    }

    /// Paste `src` into this image at (x, y), raw texel copy.
    pub fn blit(&mut self, src: &Img, x: u32, y: u32) {
        for row in 0..src.h {
            let s = src.idx(0, row);
            let d = self.idx(x, y + row);
            self.px[d..d + (src.w * 4) as usize]
                .copy_from_slice(&src.px[s..s + (src.w * 4) as usize]);
        }
    }
}

/// A single-channel u8 canvas (alpha maps, provenance, masks).
#[derive(Clone, Debug, PartialEq)]
pub struct Mask {
    pub w: u32,
    pub h: u32,
    pub px: Vec<u8>,
}

impl Mask {
    pub fn new(w: u32, h: u32) -> Self {
        Mask {
            w,
            h,
            px: vec![0; (w * h) as usize],
        }
    }

    pub fn load_gray(path: &std::path::Path) -> Result<Mask> {
        let dyn_img = image::open(path)
            .map_err(|e| Error::named("IMAGE_LOAD_FAILED", format!("{}: {e}", path.display())))?;
        let gray = dyn_img.to_luma8();
        let (w, h) = gray.dimensions();
        Ok(Mask {
            w,
            h,
            px: gray.into_raw(),
        })
    }

    pub fn save_gray(&self, path: &std::path::Path) -> Result<()> {
        let buf = image::GrayImage::from_raw(self.w, self.h, self.px.clone()).ok_or_else(|| {
            Error::named(
                "IMAGE_SAVE_FAILED",
                format!("{}: bad buffer", path.display()),
            )
        })?;
        buf.save(path)
            .map_err(|e| Error::named("IMAGE_SAVE_FAILED", format!("{}: {e}", path.display())))
    }

    /// Save as an RGBA image whose RGB is the value and alpha is 255
    /// (provenance maps are stored this way so any PNG viewer shows
    /// them; the channel that carries the value is R).
    pub fn save_rgba(&self, path: &std::path::Path) -> Result<()> {
        let mut img = Img::new(self.w, self.h);
        for i in 0..(self.w * self.h) as usize {
            let v = self.px[i];
            img.px[i * 4] = v;
            img.px[i * 4 + 1] = v;
            img.px[i * 4 + 2] = v;
            img.px[i * 4 + 3] = 255;
        }
        img.save(path)
    }

    /// Load a map stored by [`Mask::save_rgba`] (value read from R).
    pub fn load_rgba(path: &std::path::Path) -> Result<Mask> {
        let img = Img::load(path)?;
        let mut m = Mask::new(img.w, img.h);
        for i in 0..(img.w * img.h) as usize {
            m.px[i] = img.px[i * 4];
        }
        Ok(m)
    }

    #[inline]
    pub fn get(&self, x: u32, y: u32) -> u8 {
        self.px[(y * self.w + x) as usize]
    }

    #[inline]
    pub fn set(&mut self, x: u32, y: u32, v: u8) {
        let i = (y * self.w + x) as usize;
        self.px[i] = v;
    }

    pub fn crop(&self, x: u32, y: u32, w: u32, h: u32) -> Mask {
        let mut out = Mask::new(w, h);
        for row in 0..h {
            let s = ((y + row) * self.w + x) as usize;
            let d = (row * w) as usize;
            out.px[d..d + w as usize].copy_from_slice(&self.px[s..s + w as usize]);
        }
        out
    }

    pub fn count(&self, v: u8) -> u64 {
        self.px.iter().filter(|&&p| p == v).count() as u64
    }

    pub fn count_nonzero(&self) -> u64 {
        self.px.iter().filter(|&&p| p != 0).count() as u64
    }
}

/// Source-over composite of `src` onto `dst` at (ox, oy), straight
/// alpha, f32 math, round-to-nearest. This is the one compositing
/// rule the whole crate uses; the recomposite gate measures against
/// it.
pub fn composite_over(dst: &mut Img, src: &Img, ox: u32, oy: u32) {
    for sy in 0..src.h {
        for sx in 0..src.w {
            let s = src.get(sx, sy);
            let sa = s[3] as f32 / 255.0;
            if sa <= 0.0 {
                continue;
            }
            let (dx, dy) = (ox + sx, oy + sy);
            if dx >= dst.w || dy >= dst.h {
                continue;
            }
            if sa >= 1.0 {
                dst.set(dx, dy, s);
                continue;
            }
            let d = dst.get(dx, dy);
            let da = d[3] as f32 / 255.0;
            let oa = sa + da * (1.0 - sa);
            if oa <= 0.0 {
                dst.set(dx, dy, [0, 0, 0, 0]);
                continue;
            }
            let mut out = [0u8; 4];
            for c in 0..3 {
                let v = (s[c] as f32 * sa + d[c] as f32 * da * (1.0 - sa)) / oa;
                out[c] = v.round().clamp(0.0, 255.0) as u8;
            }
            out[3] = (oa * 255.0).round().clamp(0.0, 255.0) as u8;
            dst.set(dx, dy, out);
        }
    }
}

/// Dilate a mask by `r` px (Chebyshev), values preserved as max.
pub fn dilate(m: &Mask, r: u32) -> Mask {
    if r == 0 {
        return m.clone();
    }
    let mut out = m.clone();
    let r = r as i32;
    for y in 0..m.h as i32 {
        for x in 0..m.w as i32 {
            let mut best = 0u8;
            for dy in -r..=r {
                for dx in -r..=r {
                    let (nx, ny) = (x + dx, y + dy);
                    if nx >= 0 && ny >= 0 && nx < m.w as i32 && ny < m.h as i32 {
                        best = best.max(m.get(nx as u32, ny as u32));
                    }
                }
            }
            out.set(x as u32, y as u32, best);
        }
    }
    out
}
