//! RGBA image buffer plus a self-contained PNG codec.
//!
//! Encoding is deliberately minimal and deterministic: 8-bit RGBA,
//! filter type 0 on every row, a zlib stream of stored (uncompressed)
//! deflate blocks, one IDAT. The same pixels always produce the same
//! bytes, on every platform and run — that is the property the
//! determinism gate (D-1397) measures.
//!
//! Decoding covers the PNG subset intake art arrives in: colour types
//! 0 (grey), 2 (RGB), 3 (palette), 4 (grey+alpha), 6 (RGBA); bit depths
//! 1/2/4/8 for grey and palette, 8 for the rest; all five row filters;
//! interlace none and Adam7. 16-bit components are reduced by taking
//! the high byte. Anything else is a typed [`CoreError::Png`].

use crate::{CoreError, CoreResult};

/// An RGBA8 image, row-major, four bytes per pixel.
#[derive(Debug, Clone, PartialEq)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Image {
    /// A fully transparent image of the given size.
    pub fn new(width: usize, height: usize) -> Image {
        Image {
            width,
            height,
            data: vec![0; width * height * 4],
        }
    }

    /// Wrap raw RGBA bytes; length must equal `width * height * 4`.
    pub fn from_rgba(width: usize, height: usize, data: Vec<u8>) -> CoreResult<Image> {
        if data.len() != width * height * 4 {
            return Err(CoreError::Png(format!(
                "rgba buffer length {} does not match {width}x{height}",
                data.len()
            )));
        }
        Ok(Image {
            width,
            height,
            data,
        })
    }

    /// Alpha channel of pixel (x, y).
    pub fn alpha(&self, x: usize, y: usize) -> u8 {
        self.data[(y * self.width + x) * 4 + 3]
    }

    /// The pixel at linear index `i` packed as `a<<24 | b<<16 | g<<8 | r`
    /// (the little-endian `Uint32` view the reference uses).
    pub fn pixel_u32(&self, i: usize) -> u32 {
        let o = i * 4;
        u32::from_le_bytes([
            self.data[o],
            self.data[o + 1],
            self.data[o + 2],
            self.data[o + 3],
        ])
    }

    /// Write a packed pixel (same packing as [`Image::pixel_u32`]).
    pub fn set_pixel_u32(&mut self, i: usize, v: u32) {
        let o = i * 4;
        self.data[o..o + 4].copy_from_slice(&v.to_le_bytes());
    }

    /// Copy a `w`×`h` region of `src` into this image at `(dx, dy)`,
    /// overwriting (no alpha blending), clipped to this image's bounds.
    #[allow(clippy::too_many_arguments)]
    pub fn blit(
        &mut self,
        src: &Image,
        sx: usize,
        sy: usize,
        w: usize,
        h: usize,
        dx: usize,
        dy: usize,
    ) {
        for row in 0..h {
            let ty = dy + row;
            if ty >= self.height {
                break;
            }
            let srow = sy + row;
            if srow >= src.height {
                break;
            }
            for col in 0..w {
                let tx = dx + col;
                if tx >= self.width {
                    break;
                }
                let scol = sx + col;
                if scol >= src.width {
                    break;
                }
                let so = (srow * src.width + scol) * 4;
                let to = (ty * self.width + tx) * 4;
                self.data[to..to + 4].copy_from_slice(&src.data[so..so + 4]);
            }
        }
    }
}

/// CRC-32 (IEEE, as used by PNG chunks and ZIP entries).
pub fn crc32(data: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, entry) in table.iter_mut().enumerate() {
        let mut c = i as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 {
                0xEDB88320 ^ (c >> 1)
            } else {
                c >> 1
            };
        }
        *entry = c;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for &byte in data {
        crc = table[((crc ^ byte as u32) & 0xFF) as usize] ^ (crc >> 8);
    }
    crc ^ 0xFFFF_FFFF
}

/// Adler-32 (zlib trailer).
pub fn adler32(data: &[u8]) -> u32 {
    const MOD: u32 = 65521;
    let mut a: u32 = 1;
    let mut b: u32 = 0;
    for &byte in data {
        a = (a + byte as u32) % MOD;
        b = (b + a) % MOD;
    }
    (b << 16) | a
}

/// Wrap raw bytes as a zlib stream of stored deflate blocks.
pub fn zlib_store(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 65535 * 5 + 6);
    out.push(0x78);
    out.push(0x01);
    if data.is_empty() {
        out.push(1);
        out.extend_from_slice(&0u16.to_le_bytes());
        out.extend_from_slice(&(!0u16).to_le_bytes());
    }
    let mut chunks = data.chunks(65535).peekable();
    while let Some(chunk) = chunks.next() {
        let last = chunks.peek().is_none();
        out.push(if last { 1 } else { 0 });
        let len = chunk.len() as u16;
        out.extend_from_slice(&len.to_le_bytes());
        out.extend_from_slice(&(!len).to_le_bytes());
        out.extend_from_slice(chunk);
    }
    out.extend_from_slice(&adler32(data).to_be_bytes());
    out
}

/// Encode an image as a deterministic PNG (see module docs).
pub fn encode_png(image: &Image) -> Vec<u8> {
    let mut raw = Vec::with_capacity((image.width * 4 + 1) * image.height);
    for y in 0..image.height {
        raw.push(0);
        let row = y * image.width * 4;
        raw.extend_from_slice(&image.data[row..row + image.width * 4]);
    }
    let mut out = Vec::new();
    out.extend_from_slice(&[137, 80, 78, 71, 13, 10, 26, 10]);
    let mut ihdr = Vec::with_capacity(13);
    ihdr.extend_from_slice(&(image.width as u32).to_be_bytes());
    ihdr.extend_from_slice(&(image.height as u32).to_be_bytes());
    ihdr.push(8); // bit depth
    ihdr.push(6); // colour type RGBA
    ihdr.push(0); // compression
    ihdr.push(0); // filter
    ihdr.push(0); // interlace: none
    write_chunk(&mut out, b"IHDR", &ihdr);
    write_chunk(&mut out, b"IDAT", &zlib_store(&raw));
    write_chunk(&mut out, b"IEND", &[]);
    out
}

fn write_chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let mut crc_data = Vec::with_capacity(4 + data.len());
    crc_data.extend_from_slice(kind);
    crc_data.extend_from_slice(data);
    out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
}

// ---------------------------------------------------------------------------
// Decoding
// ---------------------------------------------------------------------------

struct BitReader<'a> {
    bytes: &'a [u8],
    pos: usize, // byte position
    bit: u32,   // bit position within byte
}

impl<'a> BitReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        BitReader {
            bytes,
            pos: 0,
            bit: 0,
        }
    }

    fn read_bits(&mut self, count: u32) -> CoreResult<u32> {
        let mut value = 0u32;
        for i in 0..count {
            if self.pos >= self.bytes.len() {
                return Err(CoreError::Png("deflate stream overruns input".to_string()));
            }
            let bit = (self.bytes[self.pos] >> self.bit) & 1;
            value |= (bit as u32) << i;
            self.bit += 1;
            if self.bit == 8 {
                self.bit = 0;
                self.pos += 1;
            }
        }
        Ok(value)
    }

    fn align_byte(&mut self) {
        if self.bit != 0 {
            self.bit = 0;
            self.pos += 1;
        }
    }
}

struct Huffman {
    // Canonical decoding via sorted symbols: counts per code length and
    // the symbols ordered by (length, symbol).
    counts: [u16; 16],
    symbols: Vec<u16>,
}

impl Huffman {
    fn new(lengths: &[u8]) -> CoreResult<Huffman> {
        let mut counts = [0u16; 16];
        for &len in lengths {
            if len > 15 {
                return Err(CoreError::Png("huffman code length over 15".to_string()));
            }
            counts[len as usize] += 1;
        }
        counts[0] = 0;
        let mut offsets = [0u16; 16];
        for i in 1..16 {
            offsets[i] = offsets[i - 1] + counts[i - 1];
        }
        let mut symbols = vec![0u16; lengths.iter().filter(|&&l| l > 0).count()];
        for (sym, &len) in lengths.iter().enumerate() {
            if len > 0 {
                symbols[offsets[len as usize] as usize] = sym as u16;
                offsets[len as usize] += 1;
            }
        }
        Ok(Huffman { counts, symbols })
    }

    fn decode(&self, reader: &mut BitReader) -> CoreResult<u16> {
        let mut code: i32 = 0;
        let mut first: i32 = 0;
        let mut index: i32 = 0;
        for len in 1..16 {
            code |= reader.read_bits(1)? as i32;
            let count = self.counts[len] as i32;
            if code - count < first {
                return Ok(self.symbols[(index + (code - first)) as usize]);
            }
            index += count;
            first = (first + count) << 1;
            code <<= 1;
        }
        Err(CoreError::Png("invalid huffman code".to_string()))
    }
}

const LENGTH_BASE: [u16; 29] = [
    3, 4, 5, 6, 7, 8, 9, 10, 11, 13, 15, 17, 19, 23, 27, 31, 35, 43, 51, 59, 67, 83, 99, 115, 131,
    163, 195, 227, 258,
];
const LENGTH_EXTRA: [u32; 29] = [
    0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1, 2, 2, 2, 2, 3, 3, 3, 3, 4, 4, 4, 4, 5, 5, 5, 5, 0,
];
const DIST_BASE: [u16; 30] = [
    1, 2, 3, 4, 5, 7, 9, 13, 17, 25, 33, 49, 65, 97, 129, 193, 257, 385, 513, 769, 1025, 1537,
    2049, 3073, 4097, 6145, 8193, 12289, 16385, 24577,
];
const DIST_EXTRA: [u32; 30] = [
    0, 0, 0, 0, 1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 7, 7, 8, 8, 9, 9, 10, 10, 11, 11, 12, 12, 13,
    13,
];

/// Inflate a raw deflate stream (RFC 1951). Output is capped at
/// `max_output` bytes as a decompression-bomb bound.
pub fn inflate(data: &[u8], max_output: usize) -> CoreResult<Vec<u8>> {
    let mut reader = BitReader::new(data);
    let mut out: Vec<u8> = Vec::new();
    loop {
        let bfinal = reader.read_bits(1)?;
        let btype = reader.read_bits(2)?;
        match btype {
            0 => {
                reader.align_byte();
                if reader.pos + 4 > data.len() {
                    return Err(CoreError::Png(
                        "stored block header overruns input".to_string(),
                    ));
                }
                let len = u16::from_le_bytes([data[reader.pos], data[reader.pos + 1]]) as usize;
                let nlen = u16::from_le_bytes([data[reader.pos + 2], data[reader.pos + 3]]);
                if len != (!nlen) as usize {
                    return Err(CoreError::Png(
                        "stored block length check failed".to_string(),
                    ));
                }
                reader.pos += 4;
                if reader.pos + len > data.len() {
                    return Err(CoreError::Png("stored block overruns input".to_string()));
                }
                if out.len() + len > max_output {
                    return Err(CoreError::Png("inflated data exceeds bound".to_string()));
                }
                out.extend_from_slice(&data[reader.pos..reader.pos + len]);
                reader.pos += len;
            }
            1 | 2 => {
                let (lit, dist) = if btype == 1 {
                    let mut lit_lengths = [0u8; 288];
                    for (i, len) in lit_lengths.iter_mut().enumerate() {
                        *len = if i < 144 {
                            8
                        } else if i < 256 {
                            9
                        } else if i < 280 {
                            7
                        } else {
                            8
                        };
                    }
                    (Huffman::new(&lit_lengths)?, Huffman::new(&[5u8; 30])?)
                } else {
                    let hlit = reader.read_bits(5)? as usize + 257;
                    let hdist = reader.read_bits(5)? as usize + 1;
                    let hclen = reader.read_bits(4)? as usize + 4;
                    const ORDER: [usize; 19] = [
                        16, 17, 18, 0, 8, 7, 9, 6, 10, 5, 11, 4, 12, 3, 13, 2, 14, 1, 15,
                    ];
                    let mut code_lengths = [0u8; 19];
                    for i in 0..hclen {
                        code_lengths[ORDER[i]] = reader.read_bits(3)? as u8;
                    }
                    let code_huff = Huffman::new(&code_lengths)?;
                    let total = hlit + hdist;
                    let mut lengths = vec![0u8; total];
                    let mut i = 0;
                    while i < total {
                        let sym = code_huff.decode(&mut reader)?;
                        match sym {
                            0..=15 => {
                                lengths[i] = sym as u8;
                                i += 1;
                            }
                            16 => {
                                if i == 0 {
                                    return Err(CoreError::Png(
                                        "repeat with no previous length".to_string(),
                                    ));
                                }
                                let prev = lengths[i - 1];
                                let repeat = 3 + reader.read_bits(2)? as usize;
                                for _ in 0..repeat {
                                    if i >= total {
                                        return Err(CoreError::Png(
                                            "code length repeat overruns table".to_string(),
                                        ));
                                    }
                                    lengths[i] = prev;
                                    i += 1;
                                }
                            }
                            17 => {
                                let repeat = 3 + reader.read_bits(3)? as usize;
                                i += repeat;
                                if i > total {
                                    return Err(CoreError::Png(
                                        "zero repeat overruns table".to_string(),
                                    ));
                                }
                            }
                            18 => {
                                let repeat = 11 + reader.read_bits(7)? as usize;
                                i += repeat;
                                if i > total {
                                    return Err(CoreError::Png(
                                        "zero repeat overruns table".to_string(),
                                    ));
                                }
                            }
                            _ => return Err(CoreError::Png("bad code length symbol".to_string())),
                        }
                    }
                    (
                        Huffman::new(&lengths[..hlit])?,
                        Huffman::new(&lengths[hlit..])?,
                    )
                };
                loop {
                    let sym = lit.decode(&mut reader)?;
                    if sym < 256 {
                        out.push(sym as u8);
                        if out.len() > max_output {
                            return Err(CoreError::Png("inflated data exceeds bound".to_string()));
                        }
                    } else if sym == 256 {
                        break;
                    } else {
                        let idx = (sym - 257) as usize;
                        if idx >= 29 {
                            return Err(CoreError::Png("bad length symbol".to_string()));
                        }
                        let length = LENGTH_BASE[idx] as usize
                            + reader.read_bits(LENGTH_EXTRA[idx])? as usize;
                        let dsym = dist.decode(&mut reader)? as usize;
                        if dsym >= 30 {
                            return Err(CoreError::Png("bad distance symbol".to_string()));
                        }
                        let distance =
                            DIST_BASE[dsym] as usize + reader.read_bits(DIST_EXTRA[dsym])? as usize;
                        if distance > out.len() {
                            return Err(CoreError::Png(
                                "distance too far back in deflate stream".to_string(),
                            ));
                        }
                        if out.len() + length > max_output {
                            return Err(CoreError::Png("inflated data exceeds bound".to_string()));
                        }
                        let start = out.len() - distance;
                        for k in 0..length {
                            let byte = out[start + k];
                            out.push(byte);
                        }
                    }
                }
            }
            _ => return Err(CoreError::Png("invalid deflate block type".to_string())),
        }
        if bfinal == 1 {
            break;
        }
    }
    Ok(out)
}

/// Unwrap a zlib stream (RFC 1950) and inflate its deflate payload.
pub fn zlib_inflate(data: &[u8], max_output: usize) -> CoreResult<Vec<u8>> {
    if data.len() < 2 {
        return Err(CoreError::Png("zlib stream too short".to_string()));
    }
    let cmf = data[0];
    if cmf & 0x0F != 8 {
        return Err(CoreError::Png(
            "unsupported zlib compression method".to_string(),
        ));
    }
    if (data[0] as u32 * 256 + data[1] as u32) % 31 != 0 {
        return Err(CoreError::Png("zlib header check failed".to_string()));
    }
    if data[1] & 0x20 != 0 {
        return Err(CoreError::Png(
            "preset dictionary not supported".to_string(),
        ));
    }
    inflate(&data[2..], max_output)
}

fn paeth(a: i32, b: i32, c: i32) -> u8 {
    let p = a + b - c;
    let pa = (p - a).abs();
    let pb = (p - b).abs();
    let pc = (p - c).abs();
    if pa <= pb && pa <= pc {
        a as u8
    } else if pb <= pc {
        b as u8
    } else {
        c as u8
    }
}

/// Decode a PNG into an [`Image`] (see module docs for the subset).
/// `max_pixels` bounds the decoded size as an intake safety limit.
pub fn decode_png(bytes: &[u8], max_pixels: usize) -> CoreResult<Image> {
    if bytes.len() < 8 || bytes[..8] != [137, 80, 78, 71, 13, 10, 26, 10] {
        return Err(CoreError::Png("missing PNG signature".to_string()));
    }
    let mut pos = 8usize;
    let mut width = 0usize;
    let mut height = 0usize;
    let mut bit_depth = 0u8;
    let mut colour_type = 0u8;
    let mut interlace = 0u8;
    let mut palette: Vec<[u8; 3]> = Vec::new();
    let mut trns_alpha: Vec<u8> = Vec::new();
    let mut idat: Vec<u8> = Vec::new();
    let mut seen_ihdr = false;
    while pos + 8 <= bytes.len() {
        let len = u32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]])
            as usize;
        let kind = &bytes[pos + 4..pos + 8];
        let data_start = pos + 8;
        if data_start + len > bytes.len() {
            return Err(CoreError::Png("chunk overruns input".to_string()));
        }
        let chunk = &bytes[data_start..data_start + len];
        match kind {
            b"IHDR" => {
                if len != 13 {
                    return Err(CoreError::Png("bad IHDR length".to_string()));
                }
                width = u32::from_be_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as usize;
                height = u32::from_be_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as usize;
                bit_depth = chunk[8];
                colour_type = chunk[9];
                if chunk[10] != 0 || chunk[11] != 0 {
                    return Err(CoreError::Png(
                        "unsupported compression/filter method".to_string(),
                    ));
                }
                interlace = chunk[12];
                if interlace > 1 {
                    return Err(CoreError::Png("unsupported interlace method".to_string()));
                }
                seen_ihdr = true;
            }
            b"PLTE" => {
                if len % 3 != 0 {
                    return Err(CoreError::Png("bad PLTE length".to_string()));
                }
                palette = chunk
                    .as_chunks::<3>()
                    .0
                    .iter()
                    .map(|c| [c[0], c[1], c[2]])
                    .collect();
            }
            b"tRNS" => {
                if colour_type == 3 {
                    trns_alpha = chunk.to_vec();
                }
            }
            b"IDAT" => idat.extend_from_slice(chunk),
            b"IEND" => break,
            _ => {}
        }
        pos = data_start + len + 4;
    }
    if !seen_ihdr || width == 0 || height == 0 {
        return Err(CoreError::Png("missing or empty IHDR".to_string()));
    }
    if width.saturating_mul(height) > max_pixels {
        return Err(CoreError::Png(format!(
            "image {width}x{height} exceeds pixel bound {max_pixels}"
        )));
    }
    let channels: usize = match colour_type {
        0 => 1,
        2 => 3,
        3 => 1,
        4 => 2,
        6 => 4,
        _ => {
            return Err(CoreError::Png(format!(
                "unsupported colour type {colour_type}"
            )));
        }
    };
    let supported_depth = match colour_type {
        0 => matches!(bit_depth, 1 | 2 | 4 | 8 | 16),
        3 => matches!(bit_depth, 1 | 2 | 4 | 8),
        2 | 4 | 6 => matches!(bit_depth, 8 | 16),
        _ => false,
    };
    if !supported_depth {
        return Err(CoreError::Png(format!(
            "unsupported bit depth {bit_depth} for colour type {colour_type}"
        )));
    }
    // Bits per pixel for one sample row (before filtering).
    let bpp_bits = channels * bit_depth as usize;
    let row_bytes = |w: usize| (w * bpp_bits).div_ceil(8);
    let filter_bpp = bpp_bits.div_ceil(8).max(1); // bytes per pixel for filters, min 1
    let max_raw = (row_bytes(width) + 1) * height + height * 8;
    let raw = zlib_inflate(&idat, max_raw.max(1))?;

    // Gather scanlines per pass.
    let mut image = Image::new(width, height);
    let passes: [(usize, usize, usize, usize); 7] = [
        (0, 0, 8, 8),
        (4, 0, 8, 8),
        (0, 4, 4, 8),
        (2, 0, 4, 4),
        (0, 2, 2, 4),
        (1, 0, 2, 2),
        (0, 1, 1, 2),
    ];
    let pass_list: &[(usize, usize, usize, usize)] = if interlace == 1 {
        &passes
    } else {
        &[(0, 0, 1, 1)]
    };
    let mut cursor = 0usize;
    for &(x0, y0, dx, dy) in pass_list {
        if width <= x0 || height <= y0 {
            continue;
        }
        let pw = (width - x0).div_ceil(dx);
        let ph = (height - y0).div_ceil(dy);
        let rb = row_bytes(pw);
        let mut prev_row = vec![0u8; rb];
        for py in 0..ph {
            if cursor + 1 + rb > raw.len() {
                return Err(CoreError::Png(
                    "scanline data overruns inflated stream".to_string(),
                ));
            }
            let filter = raw[cursor];
            let row = &raw[cursor + 1..cursor + 1 + rb];
            cursor += 1 + rb;
            let mut recon = vec![0u8; rb];
            for (i, &byte) in row.iter().enumerate() {
                let left = if i >= filter_bpp {
                    recon[i - filter_bpp]
                } else {
                    0
                };
                let up = prev_row[i];
                let up_left = if i >= filter_bpp {
                    prev_row[i - filter_bpp]
                } else {
                    0
                };
                let value = match filter {
                    0 => byte,
                    1 => byte.wrapping_add(left),
                    2 => byte.wrapping_add(up),
                    3 => byte.wrapping_add(((left as u16 + up as u16) / 2) as u8),
                    4 => byte.wrapping_add(paeth(left as i32, up as i32, up_left as i32)),
                    _ => return Err(CoreError::Png(format!("unknown filter type {filter}"))),
                };
                recon[i] = value;
            }
            // Expand this pass row into the image.
            for px in 0..pw {
                let x = x0 + px * dx;
                let y = y0 + py * dy;
                let (r, g, b, a) =
                    sample_pixel(&recon, px, bit_depth, colour_type, &palette, &trns_alpha)?;
                let o = (y * width + x) * 4;
                image.data[o] = r;
                image.data[o + 1] = g;
                image.data[o + 2] = b;
                image.data[o + 3] = a;
            }
            prev_row = recon;
        }
    }
    Ok(image)
}

#[allow(clippy::too_many_arguments)]
fn sample_pixel(
    row: &[u8],
    x: usize,
    bit_depth: u8,
    colour_type: u8,
    palette: &[[u8; 3]],
    trns_alpha: &[u8],
) -> CoreResult<(u8, u8, u8, u8)> {
    // Read one component of `bits` width at sample index `idx`.
    let comp = |idx: usize| -> u32 {
        match bit_depth {
            8 => row[idx] as u32,
            16 => row[2 * idx] as u32,
            1 | 2 | 4 => {
                let per_byte = 8 / bit_depth as usize;
                let byte = row[idx / per_byte];
                let shift = 8 - bit_depth as usize * (idx % per_byte + 1);
                let mask = (1u32 << bit_depth) - 1;
                ((byte >> shift) as u32) & mask
            }
            _ => 0,
        }
    };
    let scale_grey = |v: u32| -> u8 {
        match bit_depth {
            1 => {
                if v == 0 {
                    0
                } else {
                    255
                }
            }
            2 => (v * 85) as u8,
            4 => (v * 17) as u8,
            _ => v as u8,
        }
    };
    match colour_type {
        0 => {
            let v = scale_grey(comp(x));
            Ok((v, v, v, 255))
        }
        2 => Ok((
            comp(3 * x) as u8,
            comp(3 * x + 1) as u8,
            comp(3 * x + 2) as u8,
            255,
        )),
        3 => {
            let idx = comp(x) as usize;
            let entry = palette
                .get(idx)
                .ok_or_else(|| CoreError::Png("palette index out of range".to_string()))?;
            let a = trns_alpha.get(idx).copied().unwrap_or(255);
            Ok((entry[0], entry[1], entry[2], a))
        }
        4 => {
            let v = comp(2 * x) as u8;
            Ok((v, v, v, comp(2 * x + 1) as u8))
        }
        6 => Ok((
            comp(4 * x) as u8,
            comp(4 * x + 1) as u8,
            comp(4 * x + 2) as u8,
            comp(4 * x + 3) as u8,
        )),
        _ => Err(CoreError::Png(format!(
            "unsupported colour type {colour_type}"
        ))),
    }
}
