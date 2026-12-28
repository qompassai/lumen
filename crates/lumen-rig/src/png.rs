//! Minimal PNG decode/encode over the `png` crate the lumen
//! workspace already carries (root manifest, `png = "0.17"`).
//! Straight-alpha RGBA8 in memory. Bounded: a layer or atlas page
//! may not exceed [`MAX_PIXELS`] (the 64 MP class cap, in the
//! upstream MCP limits' spirit).

use std::io::Cursor;

/// Pixel cap for one decoded image (64 MP class).
pub const MAX_PIXELS: u64 = 64 * 1024 * 1024;

/// A decoded RGBA8 image, row-major, top-left origin.
#[derive(Debug, Clone, PartialEq)]
pub struct RgbaImage {
    pub width: u32,
    pub height: u32,
    /// `width * height * 4` bytes, straight alpha.
    pub rgba: Vec<u8>,
}

impl RgbaImage {
    pub fn new(width: u32, height: u32) -> Self {
        Self {
            width,
            height,
            rgba: vec![0; width as usize * height as usize * 4],
        }
    }
    pub fn pixel(&self, x: u32, y: u32) -> [u8; 4] {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        [
            self.rgba[i],
            self.rgba[i + 1],
            self.rgba[i + 2],
            self.rgba[i + 3],
        ]
    }
    pub fn set_pixel(&mut self, x: u32, y: u32, px: [u8; 4]) {
        let i = (y as usize * self.width as usize + x as usize) * 4;
        self.rgba[i..i + 4].copy_from_slice(&px);
    }
}

/// Decode PNG bytes to RGBA8. Corrupt bytes are a named refusal.
pub fn decode_png(bytes: &[u8], what: &str) -> Result<RgbaImage, String> {
    let mut decoder = png::Decoder::new(Cursor::new(bytes));
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder
        .read_info()
        .map_err(|e| format!("{what}: corrupt PNG: {e}"))?;
    let info = reader.info();
    let pixels = u64::from(info.width) * u64::from(info.height);
    if pixels > MAX_PIXELS {
        return Err(format!(
            "{what}: {pixels} pixels exceeds the {MAX_PIXELS}-pixel cap"
        ));
    }
    if info.width == 0 || info.height == 0 {
        return Err(format!("{what}: corrupt PNG: zero dimension"));
    }
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let frame = reader
        .next_frame(&mut buf)
        .map_err(|e| format!("{what}: corrupt PNG: {e}"))?;
    buf.truncate(frame.buffer_size());
    let (w, h) = (frame.width, frame.height);
    let rgba = match frame.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity(w as usize * h as usize * 4);
            for px in buf.as_chunks::<3>().0 {
                out.extend_from_slice(px);
                out.push(255);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity(w as usize * h as usize * 4);
            for g in buf {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity(w as usize * h as usize * 4);
            for px in buf.as_chunks::<2>().0 {
                out.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
            out
        }
        png::ColorType::Indexed => {
            return Err(format!(
                "{what}: indexed PNG did not expand to RGB(A); unsupported"
            ));
        }
    };
    Ok(RgbaImage {
        width: w,
        height: h,
        rgba,
    })
}

/// Encode RGBA8 as PNG bytes (deterministic encoder settings).
pub fn encode_png(img: &RgbaImage) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(&mut out, img.width, img.height);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder
            .write_header()
            .map_err(|e| format!("png encode: {e}"))?;
        writer
            .write_image_data(&img.rgba)
            .map_err(|e| format!("png encode: {e}"))?;
    }
    Ok(out)
}
