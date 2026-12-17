//! `npz` — the census clip store: a zip of `.npy` members.
//!
//! The extractor of record writes `np.savez_compressed` stores:
//! one `chNNNN.npy` per channel (f64 key arrays) plus a `_meta.npy`
//! (uint8 JSON). This module reads those stores (zip methods 0
//! stored and 8 deflate, ZIP64 extras honoured) and writes stores
//! back deterministically: stored members only, a fixed 1980-01-01
//! DOS timestamp, no extra fields — output bytes are a pure
//! function of the member list.
//!
//! The npy layer is deliberately narrow: little-endian f64 and
//! uint8 arrays, C order, header versions 1.0/2.0/3.0. Anything
//! outside that is a named refusal (TG-LAYER-NPZ), never a guess.

use std::collections::BTreeMap;
use std::io::Read;

use flate2::Crc;

use crate::{LayerError, LayerResult};

const EOCD_SIG: u32 = 0x0605_4b50;
const CENTRAL_SIG: u32 = 0x0201_4b50;
const LOCAL_SIG: u32 = 0x0403_4b50;

/// One parsed npy array: f64 data with its (rows, cols) shape, or
/// raw uint8 data (the `_meta` member).
#[derive(Debug, Clone, PartialEq)]
pub enum NpyArray {
    F64 {
        shape: (usize, usize),
        data: Vec<f64>,
    },
    U8 {
        data: Vec<u8>,
    },
}

/// A clip store member, in file order. `raw_npy` is the member's
/// exact payload bytes as read, so untouched channels can be
/// re-emitted byte-for-byte.
#[derive(Debug, Clone)]
pub struct Member {
    pub name: String,
    pub raw_npy: Vec<u8>,
    pub array: NpyArray,
}

/// A parsed clip store: members in file order, plus a name index.
#[derive(Debug, Clone)]
pub struct ClipStore {
    pub members: Vec<Member>,
}

impl ClipStore {
    pub fn get(&self, name: &str) -> Option<&Member> {
        self.members.iter().find(|m| m.name == name)
    }
}

fn err(message: impl Into<String>) -> LayerError {
    LayerError::new("TG-LAYER-NPZ", message)
}

fn u16_at(buf: &[u8], at: usize) -> LayerResult<u16> {
    buf.get(at..at + 2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .ok_or_else(|| err("truncated zip structure"))
}

fn u32_at(buf: &[u8], at: usize) -> LayerResult<u32> {
    buf.get(at..at + 4)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
        .ok_or_else(|| err("truncated zip structure"))
}

/// Parse a zip64 extra field body for (usize, csize, offset),
/// in the field's fixed order, honouring only the slots whose
/// base value was the 0xFFFFFFFF sentinel.
fn zip64_extra(extra: &[u8], mut usize_: u64, mut csize: u64, mut offset: u64) -> (u64, u64, u64) {
    let mut pos = 0usize;
    while pos + 4 <= extra.len() {
        let tag = u16::from_le_bytes([extra[pos], extra[pos + 1]]);
        let len = u16::from_le_bytes([extra[pos + 2], extra[pos + 3]]) as usize;
        let body = &extra[pos + 4..(pos + 4 + len).min(extra.len())];
        if tag == 0x0001 {
            let mut bp = 0usize;
            let mut take = |slot: u64| -> u64 {
                if slot == u64::from(u32::MAX) && bp + 8 <= body.len() {
                    let v = u64::from_le_bytes(body[bp..bp + 8].try_into().unwrap());
                    bp += 8;
                    v
                } else {
                    slot
                }
            };
            usize_ = take(usize_);
            csize = take(csize);
            offset = take(offset);
        }
        pos += 4 + len;
    }
    (usize_, csize, offset)
}

struct CentralEntry {
    name: String,
    method: u16,
    crc: u32,
    csize: u64,
    usize_: u64,
    offset: u64,
}

fn parse_central(buf: &[u8]) -> LayerResult<Vec<CentralEntry>> {
    if buf.len() < 22 {
        return Err(err("store is shorter than a zip end record"));
    }
    // Locate the End Of Central Directory record: scan the tail
    // for its signature (the record is at most 64 KiB of comment
    // past the directory).
    let scan_from = buf.len().saturating_sub(65_557 + 22);
    let mut eocd = None;
    let mut i = buf.len() - 4;
    loop {
        if u32_at(buf, i)? == EOCD_SIG {
            eocd = Some(i);
            break;
        }
        if i == scan_from {
            break;
        }
        i -= 1;
    }
    let eocd = eocd.ok_or_else(|| err("no end-of-central-directory record"))?;
    let count = u16_at(buf, eocd + 10)? as usize;
    let mut pos = u32_at(buf, eocd + 16)? as usize;
    let mut out = Vec::with_capacity(count);
    for _ in 0..count {
        if u32_at(buf, pos)? != CENTRAL_SIG {
            return Err(err("bad central directory signature"));
        }
        let method = u16_at(buf, pos + 10)?;
        let crc = u32_at(buf, pos + 16)?;
        let csize = u64::from(u32_at(buf, pos + 20)?);
        let usize_ = u64::from(u32_at(buf, pos + 24)?);
        let name_len = u16_at(buf, pos + 28)? as usize;
        let extra_len = u16_at(buf, pos + 30)? as usize;
        let comment_len = u16_at(buf, pos + 32)? as usize;
        let offset = u64::from(u32_at(buf, pos + 42)?);
        let name_bytes = buf
            .get(pos + 46..pos + 46 + name_len)
            .ok_or_else(|| err("truncated central directory name"))?;
        let name =
            String::from_utf8(name_bytes.to_vec()).map_err(|_| err("non-UTF8 member name"))?;
        let extra = buf
            .get(pos + 46 + name_len..pos + 46 + name_len + extra_len)
            .ok_or_else(|| err("truncated central directory extra"))?;
        let (usize_, csize, offset) = zip64_extra(extra, usize_, csize, offset);
        out.push(CentralEntry {
            name,
            method,
            crc,
            csize,
            usize_,
            offset,
        });
        pos += 46 + name_len + extra_len + comment_len;
    }
    Ok(out)
}

fn inflate(data: &[u8], expected: usize) -> LayerResult<Vec<u8>> {
    let mut dec = flate2::read::DeflateDecoder::new(data);
    let mut out = Vec::with_capacity(expected);
    dec.read_to_end(&mut out)
        .map_err(|e| err(format!("deflate member does not inflate: {e}")))?;
    if out.len() != expected {
        return Err(err(format!(
            "inflated size {} != central directory size {expected}",
            out.len()
        )));
    }
    Ok(out)
}

/// Parse one npy payload. Returns the array; the caller keeps the
/// raw bytes for byte-exact re-emission.
pub fn parse_npy(raw: &[u8]) -> LayerResult<NpyArray> {
    if raw.len() < 10 || &raw[0..6] != b"\x93NUMPY" {
        return Err(err("bad npy magic"));
    }
    let major = raw[6];
    let (header_len, dict_at) = match major {
        1 => (u16::from_le_bytes([raw[8], raw[9]]) as usize, 10usize),
        2 | 3 => (
            u32::from_le_bytes([raw[8], raw[9], raw[10], raw[11]]) as usize,
            12usize,
        ),
        _ => return Err(err(format!("unsupported npy version {major}"))),
    };
    let dict_bytes = raw
        .get(dict_at..dict_at + header_len)
        .ok_or_else(|| err("truncated npy header"))?;
    let dict = std::str::from_utf8(dict_bytes).map_err(|_| err("npy header is not text"))?;
    let after_key = dict
        .split("'descr':")
        .nth(1)
        .ok_or_else(|| err("npy header lacks a descr"))?;
    let descr = after_key
        .split('\'')
        .nth(1)
        .ok_or_else(|| err("npy header lacks a quoted descr"))?
        .to_string();
    if dict.contains("'fortran_order': True") {
        return Err(err("fortran-order npy is outside the census format"));
    }
    // Shape: the tuple after 'shape': — parse the integers inside.
    let shape_at = dict
        .find("'shape':")
        .ok_or_else(|| err("npy header lacks a shape"))?;
    let open = dict[shape_at..]
        .find('(')
        .ok_or_else(|| err("npy shape is not a tuple"))?
        + shape_at;
    let close = dict[open..]
        .find(')')
        .ok_or_else(|| err("npy shape tuple is unterminated"))?
        + open;
    let dims: Vec<usize> = dict[open + 1..close]
        .split(',')
        .filter_map(|s| s.trim().parse::<usize>().ok())
        .collect();
    let data = &raw[dict_at + header_len..];
    match descr.as_str() {
        "<f8" | "=f8" | "f8" => {
            let (rows, cols) = match dims.as_slice() {
                [r, c] => (*r, *c),
                [n] => (*n, 1),
                _ => return Err(err(format!("f64 npy shape {dims:?} is not 1- or 2-D"))),
            };
            if data.len() != rows * cols * 8 {
                return Err(err("f64 npy payload size does not match its shape"));
            }
            let mut vals = Vec::with_capacity(rows * cols);
            for chunk in data.as_chunks::<8>().0 {
                vals.push(f64::from_le_bytes(*chunk));
            }
            Ok(NpyArray::F64 {
                shape: (rows, cols),
                data: vals,
            })
        }
        "|u1" | "u1" | "|b1" => {
            let n: usize = dims.iter().product();
            if data.len() != n {
                return Err(err("u8 npy payload size does not match its shape"));
            }
            Ok(NpyArray::U8 {
                data: data.to_vec(),
            })
        }
        _ => Err(err(format!(
            "npy descr {descr:?} is outside the census format"
        ))),
    }
}

/// Serialise an f64 (rows, cols) array as a v1.0 npy payload.
pub fn write_npy_f64(shape: (usize, usize), data: &[f64]) -> Vec<u8> {
    assert_eq!(data.len(), shape.0 * shape.1, "npy data matches shape");
    let dict = format!(
        "{{'descr': '<f8', 'fortran_order': False, 'shape': ({}, {}), }}",
        shape.0, shape.1
    );
    write_npy_header(&dict, data.iter().flat_map(|v| v.to_le_bytes()).collect())
}

/// Serialise uint8 data as a v1.0 npy payload.
pub fn write_npy_u8(data: &[u8]) -> Vec<u8> {
    let dict = format!(
        "{{'descr': '|u1', 'fortran_order': False, 'shape': ({},), }}",
        data.len()
    );
    write_npy_header(&dict, data.to_vec())
}

fn write_npy_header(dict: &str, payload: Vec<u8>) -> Vec<u8> {
    // v1.0: magic + version + u16 header length; the whole header
    // (10 + dict) is padded with spaces to a multiple of 64 and
    // terminated by a newline, per the format.
    let mut header = dict.as_bytes().to_vec();
    let total = 10 + header.len() + 1;
    let pad = (64 - (total % 64)) % 64;
    header.resize(header.len() + pad, b' ');
    header.push(b'\n');
    let mut out = Vec::with_capacity(10 + header.len() + payload.len());
    out.extend_from_slice(b"\x93NUMPY");
    out.extend_from_slice(&[1, 0]);
    out.extend_from_slice(&(header.len() as u16).to_le_bytes());
    out.extend_from_slice(&header);
    out.extend_from_slice(&payload);
    out
}

/// Read a census clip store from its bytes.
pub fn read_store(bytes: &[u8]) -> LayerResult<ClipStore> {
    let central = parse_central(bytes)?;
    let mut members = Vec::with_capacity(central.len());
    let mut seen = BTreeMap::new();
    for entry in &central {
        if seen.insert(entry.name.clone(), ()).is_some() {
            return Err(err(format!("duplicate member {:?}", entry.name)));
        }
        let at = usize::try_from(entry.offset).map_err(|_| err("local header offset overflows"))?;
        if u32_at(bytes, at)? != LOCAL_SIG {
            return Err(err("bad local header signature"));
        }
        let name_len = u16_at(bytes, at + 26)? as usize;
        let extra_len = u16_at(bytes, at + 28)? as usize;
        let data_at = at + 30 + name_len + extra_len;
        let csize = usize::try_from(entry.csize).map_err(|_| err("member size overflows"))?;
        let raw_compressed = bytes
            .get(data_at..data_at + csize)
            .ok_or_else(|| err("truncated member data"))?;
        let usize_ = usize::try_from(entry.usize_).map_err(|_| err("member size overflows"))?;
        let payload = match entry.method {
            0 => {
                if csize != usize_ {
                    return Err(err("stored member size mismatch"));
                }
                raw_compressed.to_vec()
            }
            8 => inflate(raw_compressed, usize_)?,
            m => return Err(err(format!("zip method {m} is outside the census format"))),
        };
        let mut crc = Crc::new();
        crc.update(&payload);
        if crc.sum() != entry.crc {
            return Err(err(format!("CRC mismatch on member {:?}", entry.name)));
        }
        let array = parse_npy(&payload)?;
        members.push(Member {
            name: entry.name.clone(),
            raw_npy: payload,
            array,
        });
    }
    Ok(ClipStore { members })
}

/// Write members (name, npy payload) as a deterministic store:
/// stored method, fixed DOS date 1980-01-01, no extra fields.
pub fn write_store(members: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut central = Vec::new();
    for (name, payload) in members {
        let mut crc = Crc::new();
        crc.update(payload);
        let crc = crc.sum();
        let offset = out.len() as u32;
        let size = payload.len() as u32;
        // Local header.
        out.extend_from_slice(&LOCAL_SIG.to_le_bytes());
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: stored
        out.extend_from_slice(&0u16.to_le_bytes()); // mod time
        out.extend_from_slice(&0x21u16.to_le_bytes()); // mod date: 1980-01-01
        out.extend_from_slice(&crc.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&(name.len() as u16).to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name.as_bytes());
        out.extend_from_slice(payload);
        // Central directory entry (accumulated, emitted at the end).
        central.extend_from_slice(&CENTRAL_SIG.to_le_bytes());
        central.extend_from_slice(&20u16.to_le_bytes()); // version made by
        central.extend_from_slice(&20u16.to_le_bytes()); // version needed
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes());
        central.extend_from_slice(&0x21u16.to_le_bytes());
        central.extend_from_slice(&crc.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&size.to_le_bytes());
        central.extend_from_slice(&(name.len() as u16).to_le_bytes());
        central.extend_from_slice(&0u16.to_le_bytes()); // extra
        central.extend_from_slice(&0u16.to_le_bytes()); // comment
        central.extend_from_slice(&0u16.to_le_bytes()); // disk
        central.extend_from_slice(&0u16.to_le_bytes()); // internal attrs
        central.extend_from_slice(&0u32.to_le_bytes()); // external attrs
        central.extend_from_slice(&offset.to_le_bytes());
        central.extend_from_slice(name.as_bytes());
    }
    let cd_at = out.len() as u32;
    let cd_len = central.len() as u32;
    out.extend_from_slice(&central);
    out.extend_from_slice(&EOCD_SIG.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // disk
    out.extend_from_slice(&0u16.to_le_bytes()); // cd disk
    out.extend_from_slice(&(members.len() as u16).to_le_bytes());
    out.extend_from_slice(&(members.len() as u16).to_le_bytes());
    out.extend_from_slice(&cd_len.to_le_bytes());
    out.extend_from_slice(&cd_at.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes()); // comment len
    out
}
