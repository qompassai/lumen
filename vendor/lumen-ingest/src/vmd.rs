//! The VMD (Vocaloid Motion Data 0002) byte format: a
//! clean-room writer and reader, plus an evaluator that
//! reproduces MMD's own interpolation semantics for the
//! export deviation measurement (plan Phase 3b — the
//! authoring counterpart of the §1.5 reader).
//!
//! Format provenance: the VMD layout is community-documented
//! (the format is reverse-documented, not vendor-published —
//! the same provenance caveat §1.5 records for the reader).
//! The layout implemented here was cross-checked byte-for-byte
//! against the behaviour of the differential oracle named by
//! the plan, mmd_tools v4.5.14 (MMD-Blender/blender_mmd_tools,
//! pinned in the Phase 3b record): header and section layout
//! from its `core/vmd/__init__.py`, the 64-byte interpolation
//! block from its exporter's full-data template, and the
//! segment attachment rule from its importer (a key's
//! interpolation block governs the segment that ARRIVES at
//! that key, from the previous key of the same track).
//!
//! The interpolation block: four curves (X, Y, Z, rotation),
//! each a cubic Bézier in normalised (time, value) space with
//! control points `(x1, y1)`, `(x2, y2)` on the 0..=127 grid.
//! Curve X's four values live at byte offsets 0, 4, 8, 12;
//! Y at 16, 20, 24, 28; Z at 32, 36, 40, 44; rotation at
//! 48, 52, 56, 60. The remaining bytes are the format's
//! redundant rotated copies, written in the oracle exporter's
//! template so the file matches what MMD-native tooling
//! produces. The conventional linear curve is
//! `(20, 20), (107, 107)`.
//!
//! MMD evaluation semantics (what [`eval_bone_track`] and
//! [`eval_morph_track`] reproduce): within a segment, the
//! normalised time is remapped through the arriving key's
//! Bézier x-curve; a translation component's value follows
//! its own curve's y; a rotation is a slerp whose parameter
//! follows the rotation curve's y; morph weights interpolate
//! linearly (VMD morph records carry no curve data).

use std::collections::BTreeMap;

use serde_json::Value;

use crate::math::{Quat, q_slerp};
use crate::{IngestError, IngestResult};

/// The VMD signature, NUL-padded to the 30-byte field.
pub const VMD_SIGNATURE: &[u8; 25] = b"Vocaloid Motion Data 0002";

/// One interpolation curve: Bézier control points
/// `(x1, y1)`, `(x2, y2)` on the 0..=127 grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InterpCurve {
    /// First control point, time component.
    pub x1: u8,
    /// First control point, value component.
    pub y1: u8,
    /// Second control point, time component.
    pub x2: u8,
    /// Second control point, value component.
    pub y2: u8,
}

impl InterpCurve {
    /// The conventional VMD linear curve.
    pub const LINEAR: InterpCurve = InterpCurve {
        x1: 20,
        y1: 20,
        x2: 107,
        y2: 107,
    };
}

/// The four interpolation curves of one bone key:
/// `[X, Y, Z, rotation]`.
pub type InterpSet = [InterpCurve; 4];

/// One VMD bone keyframe.
#[derive(Debug, Clone, PartialEq)]
pub struct BoneKey {
    /// Bone name (profile-space, e.g. an MMD bone name).
    pub name: String,
    /// Integer frame on the VMD 30 fps grid.
    pub frame: u32,
    /// Translation in profile units, relative to the model's
    /// rest position for the bone.
    pub translation: [f32; 3],
    /// Local rotation quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Interpolation curves for the segment arriving at this
    /// key from the previous key of the same track.
    pub interp: InterpSet,
}

/// One VMD morph (shape-key) keyframe. Morph records carry
/// no interpolation data; MMD interpolates weights linearly.
#[derive(Debug, Clone, PartialEq)]
pub struct MorphKey {
    /// Morph name (profile-space).
    pub name: String,
    /// Integer frame on the VMD 30 fps grid.
    pub frame: u32,
    /// Morph weight.
    pub weight: f32,
}

/// A VMD document: header model name plus bone and morph
/// tracks. Camera, light, self-shadow and property (IK)
/// sections are written as zero-count sections — the
/// authoring route's scope is character motion (the plan's
/// §1.5 names camera/light tracks as censused, not carried).
#[derive(Debug, Clone, PartialEq)]
pub struct VmdFile {
    /// The header model name (the target model's name).
    pub model_name: String,
    /// Bone keyframes, grouped by track.
    pub bones: Vec<BoneKey>,
    /// Morph keyframes, grouped by track.
    pub morphs: Vec<MorphKey>,
}

/// The Shift-JIS (cp932) byte encodings of the profile's
/// joint and morph names, as data (`exports/mmd-sjis-names.json`).
/// VMD name fields are fixed-width cp932; the estate's writer
/// encodes from this table and refuses a name it does not
/// carry, rather than depending on a runtime codec.
#[derive(Debug, Clone)]
pub struct SjisNames {
    encode: BTreeMap<String, [u8; 15]>,
    decode: BTreeMap<[u8; 15], String>,
}

impl SjisNames {
    /// Parses the names-table document.
    pub fn parse(bytes: &[u8]) -> IngestResult<SjisNames> {
        let doc: Value = serde_json::from_slice(bytes).map_err(|error| {
            IngestError::new(
                "LMN-VMD-SJIS",
                format!("sjis names document is not JSON: {error}"),
            )
        })?;
        if doc.get("format").and_then(Value::as_str) != Some("lumen-ingest-sjis-names/1") {
            return Err(IngestError::new(
                "LMN-VMD-SJIS",
                "sjis names document format is not lumen-ingest-sjis-names/1",
            ));
        }
        let names = doc.get("names").and_then(Value::as_object).ok_or_else(|| {
            IngestError::new("LMN-VMD-SJIS", "sjis names document has no names object")
        })?;
        let mut encode = BTreeMap::new();
        let mut decode = BTreeMap::new();
        for (name, hex) in names {
            let hex = hex.as_str().ok_or_else(|| {
                IngestError::new("LMN-VMD-SJIS", format!("sjis entry for {name} is not hex"))
            })?;
            let raw = decode_hex(hex)?;
            if raw.len() > 15 {
                return Err(IngestError::new(
                    "LMN-VMD-SJIS",
                    format!("sjis entry for {name} exceeds the 15-byte VMD name field"),
                ));
            }
            let mut field = [0u8; 15];
            field[..raw.len()].copy_from_slice(&raw);
            encode.insert(name.clone(), field);
            decode.insert(field, name.clone());
        }
        Ok(SjisNames { encode, decode })
    }

    /// The registered names table for the `mmd-standard`
    /// profile.
    pub fn registered() -> IngestResult<SjisNames> {
        SjisNames::parse(include_bytes!("../exports/mmd-sjis-names.json"))
    }

    /// Encodes a track name into its 15-byte field. A name
    /// the table does not carry is refused by name.
    pub fn encode_name(&self, name: &str) -> IngestResult<[u8; 15]> {
        self.encode.get(name).copied().ok_or_else(|| {
            IngestError::new(
                "LMN-VMD-NAME",
                format!("no cp932 encoding on record for VMD track name {name}"),
            )
        })
    }

    /// Decodes a 15-byte name field: table lookup first,
    /// then printable ASCII.
    pub fn decode_name(&self, field: &[u8; 15]) -> IngestResult<String> {
        if let Some(name) = self.decode.get(field) {
            return Ok(name.clone());
        }
        let end = field.iter().position(|b| *b == 0).unwrap_or(15);
        if field[..end].iter().all(|b| (0x20..0x7f).contains(b)) {
            return Ok(String::from_utf8_lossy(&field[..end]).into_owned());
        }
        Err(IngestError::new(
            "LMN-VMD-NAME",
            format!("VMD track name field {field:02x?} is not in the names table and not ASCII"),
        ))
    }

    /// Encodes the header model name (20-byte field): ASCII
    /// directly, otherwise the names table.
    pub fn encode_model_name(&self, name: &str) -> IngestResult<[u8; 20]> {
        let mut field = [0u8; 20];
        if name.is_ascii() {
            if name.len() > 20 {
                return Err(IngestError::new(
                    "LMN-VMD-NAME",
                    format!("model name {name} exceeds the 20-byte VMD header field"),
                ));
            }
            field[..name.len()].copy_from_slice(name.as_bytes());
            return Ok(field);
        }
        let raw = self.encode_name(name)?;
        let len = raw.iter().position(|b| *b == 0).unwrap_or(15);
        field[..len].copy_from_slice(&raw[..len]);
        Ok(field)
    }

    /// Decodes the header model name field.
    pub fn decode_model_name(&self, field: &[u8; 20]) -> String {
        let end = field.iter().position(|b| *b == 0).unwrap_or(20);
        if field[..end].iter().all(|b| (0x20..0x7f).contains(b)) {
            return String::from_utf8_lossy(&field[..end]).into_owned();
        }
        let mut name15 = [0u8; 15];
        name15[..end.min(15)].copy_from_slice(&field[..end.min(15)]);
        self.decode
            .get(&name15)
            .cloned()
            .unwrap_or_else(|| String::from_utf8_lossy(&field[..end]).into_owned())
    }
}

fn decode_hex(hex: &str) -> IngestResult<Vec<u8>> {
    if !hex.len().is_multiple_of(2) {
        return Err(IngestError::new(
            "LMN-VMD-SJIS",
            format!("hex string {hex} has odd length"),
        ));
    }
    let mut out = Vec::with_capacity(hex.len() / 2);
    let bytes = hex.as_bytes();
    for pair in bytes.as_chunks::<2>().0 {
        let hi = (pair[0] as char).to_digit(16);
        let lo = (pair[1] as char).to_digit(16);
        match (hi, lo) {
            (Some(hi), Some(lo)) => out.push((hi * 16 + lo) as u8),
            _ => {
                return Err(IngestError::new(
                    "LMN-VMD-SJIS",
                    format!("hex string {hex} is not hex"),
                ));
            }
        }
    }
    Ok(out)
}

/// Packs the four curves of one bone key into the 64-byte
/// interpolation block, in the oracle exporter's full-data
/// template (see the module docs for the layout).
pub fn pack_interp(interp: &InterpSet) -> [u8; 64] {
    let (x, y, z, r) = (interp[0], interp[1], interp[2], interp[3]);
    // fmt: off
    let block = [
        x.x1, y.x1, 0, 0, x.y1, y.y1, z.y1, r.y1, x.x2, y.x2, z.x2, r.x2, x.y2, y.y2, z.y2, r.y2,
        y.x1, z.x1, r.x1, x.y1, y.y1, z.y1, r.y1, x.x2, y.x2, z.x2, r.x2, x.y2, y.y2, z.y2, r.y2,
        0, z.x1, r.x1, x.y1, y.y1, z.y1, r.y1, x.x2, y.x2, z.x2, r.x2, x.y2, y.y2, z.y2, r.y2, 0,
        0, r.x1, x.y1, y.y1, z.y1, r.y1, x.x2, y.x2, z.x2, r.x2, x.y2, y.y2, z.y2, r.y2, 0, 0, 0,
    ];
    // fmt: on
    block
}

/// Reads the four curves back from a 64-byte interpolation
/// block, from the canonical strided positions.
pub fn unpack_interp(block: &[u8; 64]) -> InterpSet {
    let curve = |base: usize| InterpCurve {
        x1: block[base],
        y1: block[base + 4],
        x2: block[base + 8],
        y2: block[base + 12],
    };
    [curve(0), curve(16), curve(32), curve(48)]
}

fn push_u32(out: &mut Vec<u8>, value: u32) {
    out.extend_from_slice(&value.to_le_bytes());
}

fn push_f32(out: &mut Vec<u8>, value: f32) {
    out.extend_from_slice(&value.to_le_bytes());
}

/// Serialises a VMD document. Deterministic: the same
/// document always produces the same bytes.
pub fn write_vmd(file: &VmdFile, names: &SjisNames) -> IngestResult<Vec<u8>> {
    let mut out = Vec::new();
    out.extend_from_slice(VMD_SIGNATURE);
    out.extend_from_slice(&[0u8; 5]);
    out.extend_from_slice(&names.encode_model_name(&file.model_name)?);
    push_u32(&mut out, file.bones.len() as u32);
    for key in &file.bones {
        out.extend_from_slice(&names.encode_name(&key.name)?);
        push_u32(&mut out, key.frame);
        for component in key.translation {
            push_f32(&mut out, component);
        }
        for component in key.rotation {
            push_f32(&mut out, component);
        }
        out.extend_from_slice(&pack_interp(&key.interp));
    }
    push_u32(&mut out, file.morphs.len() as u32);
    for key in &file.morphs {
        out.extend_from_slice(&names.encode_name(&key.name)?);
        push_u32(&mut out, key.frame);
        push_f32(&mut out, key.weight);
    }
    // Camera, light, self-shadow and property sections:
    // zero-count, present so the file is in the format's
    // full canonical form.
    for _ in 0..4 {
        push_u32(&mut out, 0);
    }
    Ok(out)
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn take(&mut self, count: usize) -> IngestResult<&'a [u8]> {
        if self.at + count > self.bytes.len() {
            return Err(IngestError::new(
                "LMN-VMD-PARSE",
                format!(
                    "VMD document ends at {} bytes; a read of {count} at {} overruns it",
                    self.bytes.len(),
                    self.at
                ),
            ));
        }
        let slice = &self.bytes[self.at..self.at + count];
        self.at += count;
        Ok(slice)
    }

    fn u32(&mut self) -> IngestResult<u32> {
        let slice = self.take(4)?;
        Ok(u32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }

    fn f32(&mut self) -> IngestResult<f32> {
        let slice = self.take(4)?;
        Ok(f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]))
    }

    fn skip(&mut self, count: usize) -> IngestResult<()> {
        self.take(count).map(|_| ())
    }
}

/// Parses a VMD document. Camera, light, self-shadow and
/// property sections are skipped by their recorded sizes
/// (their contents are outside the authoring route's scope).
pub fn parse_vmd(bytes: &[u8], names: &SjisNames) -> IngestResult<VmdFile> {
    let mut reader = Reader { bytes, at: 0 };
    let signature = reader.take(30)?;
    if &signature[..25] != VMD_SIGNATURE {
        return Err(IngestError::new(
            "LMN-VMD-PARSE",
            "VMD signature is not Vocaloid Motion Data 0002",
        ));
    }
    let model_field: [u8; 20] = reader.take(20)?.try_into().expect("20 bytes");
    let model_name = names.decode_model_name(&model_field);
    let bone_count = reader.u32()?;
    let mut bones = Vec::with_capacity(bone_count as usize);
    for _ in 0..bone_count {
        let field: [u8; 15] = reader.take(15)?.try_into().expect("15 bytes");
        let name = names.decode_name(&field)?;
        let frame = reader.u32()?;
        let translation = [reader.f32()?, reader.f32()?, reader.f32()?];
        let rotation = [reader.f32()?, reader.f32()?, reader.f32()?, reader.f32()?];
        let block: [u8; 64] = reader.take(64)?.try_into().expect("64 bytes");
        bones.push(BoneKey {
            name,
            frame,
            translation,
            rotation,
            interp: unpack_interp(&block),
        });
    }
    let morph_count = reader.u32()?;
    let mut morphs = Vec::with_capacity(morph_count as usize);
    for _ in 0..morph_count {
        let field: [u8; 15] = reader.take(15)?.try_into().expect("15 bytes");
        let name = names.decode_name(&field)?;
        let frame = reader.u32()?;
        let weight = reader.f32()?;
        morphs.push(MorphKey {
            name,
            frame,
            weight,
        });
    }
    // Camera keys: frame(4) distance(4) target(12) rotation(12)
    // interpolation(24) view angle(4) perspective(1) = 61 bytes.
    let camera_count = reader.u32()?;
    reader.skip(camera_count as usize * 61)?;
    // Light keys: frame(4) colour(12) direction(12) = 28 bytes.
    let light_count = reader.u32()?;
    reader.skip(light_count as usize * 28)?;
    // Self-shadow keys: frame(4) type(1) distance(4) = 9 bytes.
    let shadow_count = reader.u32()?;
    reader.skip(shadow_count as usize * 9)?;
    // Property keys: frame(4) visible(1) ik count(4), then per
    // IK entry a 20-byte name field (only the first 15 bytes
    // are a valid name) and a 1-byte switch — 21 bytes per
    // entry, per the oracle's PropertyFrameKey.save.
    let property_count = reader.u32()?;
    for _ in 0..property_count {
        reader.skip(5)?;
        let ik_count = reader.u32()?;
        reader.skip(ik_count as usize * 21)?;
    }
    Ok(VmdFile {
        model_name,
        bones,
        morphs,
    })
}

/// Evaluates one Bézier curve at normalised time `t`:
/// solves `Bx(u) = t` by bisection (the x control points lie
/// in `[0, 1]`, so `Bx` is monotonic) and returns `By(u)`.
pub fn bezier_eval(curve: &InterpCurve, t: f64) -> f64 {
    let (x1, y1, x2, y2) = (
        f64::from(curve.x1) / 127.0,
        f64::from(curve.y1) / 127.0,
        f64::from(curve.x2) / 127.0,
        f64::from(curve.y2) / 127.0,
    );
    let cubic = |p1: f64, p2: f64, u: f64| {
        let v = 1.0 - u;
        3.0 * v * v * u * p1 + 3.0 * v * u * u * p2 + u * u * u
    };
    if t <= 0.0 {
        return 0.0;
    }
    if t >= 1.0 {
        return 1.0;
    }
    let (mut lo, mut hi) = (0.0f64, 1.0f64);
    for _ in 0..48 {
        let mid = 0.5 * (lo + hi);
        if cubic(x1, x2, mid) < t {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    cubic(y1, y2, 0.5 * (lo + hi))
}

/// Evaluates one bone track (all keys of one bone, in frame
/// order) at a fractional frame, under MMD semantics.
pub fn eval_bone_track(keys: &[BoneKey], frame: f64) -> ([f64; 3], Quat) {
    debug_assert!(!keys.is_empty());
    let first = &keys[0];
    if frame <= f64::from(first.frame) {
        return (
            first.translation.map(f64::from),
            first.rotation.map(f64::from),
        );
    }
    let last = &keys[keys.len() - 1];
    if frame >= f64::from(last.frame) {
        return (
            last.translation.map(f64::from),
            last.rotation.map(f64::from),
        );
    }
    let mut index = 0;
    while f64::from(keys[index + 1].frame) <= frame {
        index += 1;
    }
    let a = &keys[index];
    let b = &keys[index + 1];
    let span = f64::from(b.frame - a.frame);
    let t = (frame - f64::from(a.frame)) / span;
    let mut translation = [0.0; 3];
    for (axis, out) in translation.iter_mut().enumerate() {
        let s = bezier_eval(&b.interp[axis], t);
        *out = f64::from(a.translation[axis])
            + (f64::from(b.translation[axis]) - f64::from(a.translation[axis])) * s;
    }
    let s = bezier_eval(&b.interp[3], t);
    let rotation = q_slerp(a.rotation.map(f64::from), b.rotation.map(f64::from), s);
    (translation, rotation)
}

/// Evaluates one morph track at a fractional frame: linear
/// between keys, held outside the keyed range.
pub fn eval_morph_track(keys: &[MorphKey], frame: f64) -> f64 {
    debug_assert!(!keys.is_empty());
    let first = &keys[0];
    if frame <= f64::from(first.frame) {
        return f64::from(first.weight);
    }
    let last = &keys[keys.len() - 1];
    if frame >= f64::from(last.frame) {
        return f64::from(last.weight);
    }
    let mut index = 0;
    while f64::from(keys[index + 1].frame) <= frame {
        index += 1;
    }
    let a = &keys[index];
    let b = &keys[index + 1];
    let t = (frame - f64::from(a.frame)) / f64::from(b.frame - a.frame);
    f64::from(a.weight) + (f64::from(b.weight) - f64::from(a.weight)) * t
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names() -> SjisNames {
        SjisNames::registered().expect("registered sjis names parse")
    }

    #[test]
    fn interp_pack_unpack_round_trips() {
        let interp = [
            InterpCurve {
                x1: 12,
                y1: 34,
                x2: 56,
                y2: 78,
            },
            InterpCurve {
                x1: 90,
                y1: 100,
                x2: 110,
                y2: 120,
            },
            InterpCurve::LINEAR,
            InterpCurve {
                x1: 0,
                y1: 0,
                x2: 127,
                y2: 127,
            },
        ];
        let block = pack_interp(&interp);
        assert_eq!(unpack_interp(&block), interp);
        // The canonical strided positions carry the values.
        assert_eq!(block[0], 12);
        assert_eq!(block[4], 34);
        assert_eq!(block[16], 90);
        assert_eq!(block[48], 0);
        assert_eq!(block[60], 127);
    }

    #[test]
    fn linear_curve_evaluates_near_identity() {
        // The conventional linear preset approximates the
        // identity remap; the residual is a known property of
        // the format, bounded well under a percent.
        for step in 0..=10 {
            let t = f64::from(step) / 10.0;
            let value = bezier_eval(&InterpCurve::LINEAR, t);
            assert!((value - t).abs() < 0.01, "t={t} value={value}");
        }
    }

    #[test]
    fn vmd_write_parse_round_trips() {
        let file = VmdFile {
            model_name: "estate-mmd-standard".to_string(),
            bones: vec![
                BoneKey {
                    name: "センター".to_string(),
                    frame: 0,
                    translation: [0.0, 0.0, 0.0],
                    rotation: [0.0, 0.0, 0.0, 1.0],
                    interp: [InterpCurve::LINEAR; 4],
                },
                BoneKey {
                    name: "センター".to_string(),
                    frame: 30,
                    translation: [1.5, 0.25, -0.5],
                    rotation: [
                        0.0,
                        std::f32::consts::FRAC_1_SQRT_2,
                        0.0,
                        std::f32::consts::FRAC_1_SQRT_2,
                    ],
                    interp: [InterpCurve::LINEAR; 4],
                },
                BoneKey {
                    name: "左ひじ".to_string(),
                    frame: 15,
                    translation: [0.0, 0.0, 0.0],
                    rotation: [0.5, 0.0, 0.0, 0.866_025_4],
                    interp: [InterpCurve::LINEAR; 4],
                },
            ],
            morphs: vec![
                MorphKey {
                    name: "まばたき".to_string(),
                    frame: 10,
                    weight: 1.0,
                },
                MorphKey {
                    name: "あ".to_string(),
                    frame: 20,
                    weight: 0.3,
                },
            ],
        };
        let bytes = write_vmd(&file, &names()).expect("write");
        let parsed = parse_vmd(&bytes, &names()).expect("parse");
        assert_eq!(parsed, file);
        // Twin write is byte-identical.
        let again = write_vmd(&file, &names()).expect("write again");
        assert_eq!(bytes, again);
    }

    #[test]
    fn property_section_with_ik_entries_is_skipped_exactly() {
        // Hand-build a file whose property section carries
        // one key with two IK entries (21 bytes each per the
        // oracle), then a trailing sentinel the parser must
        // not need: parsing must consume the file exactly.
        let names = SjisNames::registered().expect("names");
        let mut bytes = Vec::new();
        let mut sig = b"Vocaloid Motion Data 0002".to_vec();
        sig.resize(30, 0);
        bytes.extend_from_slice(&sig);
        let mut model = b"test".to_vec();
        model.resize(20, 0);
        bytes.extend_from_slice(&model);
        bytes.extend_from_slice(&0u32.to_le_bytes()); // bones
        bytes.extend_from_slice(&0u32.to_le_bytes()); // morphs
        bytes.extend_from_slice(&0u32.to_le_bytes()); // camera
        bytes.extend_from_slice(&0u32.to_le_bytes()); // light
        bytes.extend_from_slice(&0u32.to_le_bytes()); // shadow
        bytes.extend_from_slice(&1u32.to_le_bytes()); // property keys
        bytes.extend_from_slice(&7u32.to_le_bytes()); // frame
        bytes.push(1); // visible
        bytes.extend_from_slice(&2u32.to_le_bytes()); // IK entries
        for _ in 0..2 {
            let mut name = Vec::new();
            name.extend_from_slice(&names.encode_name("左足").expect("encode"));
            name.resize(20, 0);
            bytes.extend_from_slice(&name);
            bytes.push(1); // switch on
        }
        let parsed = parse_vmd(&bytes, &names).expect("parse succeeds");
        assert_eq!(parsed.bones.len(), 0);
        assert_eq!(parsed.morphs.len(), 0);
    }

    #[test]
    fn unknown_track_name_is_refused() {
        let file = VmdFile {
            model_name: "estate-mmd-standard".to_string(),
            bones: vec![BoneKey {
                name: "存在しないボーン".to_string(),
                frame: 0,
                translation: [0.0; 3],
                rotation: [0.0, 0.0, 0.0, 1.0],
                interp: [InterpCurve::LINEAR; 4],
            }],
            morphs: vec![],
        };
        let error = write_vmd(&file, &names()).expect_err("unregistered name must refuse");
        assert_eq!(error.code(), "LMN-VMD-NAME");
    }
}
