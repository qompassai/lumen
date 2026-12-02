//! Unity PPtr sprite-swap clip decode (host-gap L3).
//!
//! Unity clips in streamed/PPtr storage — the storage class a
//! 3,127-clip scan found uniform across one shipped 2D title's
//! 40,536 clips (proving-ground harvest W12) — carry no dense
//! float arrays. A sprite-swap clip is:
//!
//! - one generic binding of typeID 212 (SpriteRenderer) marked
//!   `isPPtrCurve`, among possibly several float bindings;
//! - a PPtr curve mapping table: the sprites the swap steps
//!   through, in mapping order (an entry may repeat — the
//!   sequence, not the set, is the animation);
//! - a streamed clip: sparse key frames. Each frame is a time
//!   (f32 bits), a key count (u32), and that many 5-word key
//!   records `[curve index u32, slope word, slope word, coeff
//!   word, value f32 bits]`. A head frame at the -FLT_MAX
//!   sentinel carries the state at the window's begin; a tail
//!   frame at +inf with zero keys closes the stream. A PPtr
//!   curve's key value is its mapping index, as a float.
//! - a dense-clip header declaring the frame window
//!   (frame count, sample rate, begin time) with curve count
//!   zero: the window is dense, the samples are streamed.
//!
//! This module decodes that class from a `unity-streamed-clip/1`
//! document (the serialized container, extracted mechanically
//! from a bundle) into lumen's staging grammar: the window, the
//! binding, and the ordered sprite keys. A clip whose dense
//! header declares float curves is a DIFFERENT storage class
//! and refuses by name (`dense_float_storage`) — no silent
//! misread of a dense-float clip as a sprite swap.
//!
//! Bloch: origin_lane ntranch (W12 evidence), content = generic
//! 2D sprite-swap timing mechanism, sfw mechanism. No game
//! artefact is a fixture here; the tests' fixtures are
//! synthetic documents built to the verified shape.

use serde_json::Value;

use crate::IngestError;

/// The document format this decoder reads.
pub const FORMAT: &str = "unity-streamed-clip/1";

/// The Unity class id of a SpriteRenderer binding.
pub const SPRITE_RENDERER_TYPE_ID: i64 = 212;

const HEAD_SENTINEL_BITS: u32 = 0xFF7F_FFFF; // -FLT_MAX
const TAIL_SENTINEL_BITS: u32 = 0x7F80_0000; // +inf

/// The one generic binding a sprite-swap clip animates.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SpriteBinding {
    /// Index of the binding in the clip's binding table; the
    /// streamed curve index that carries the swap.
    pub index: usize,
    pub type_id: i64,
    pub path: i64,
    pub attribute: i64,
}

/// One sprite key: at `time`, the renderer shows the sprite at
/// `mapping_index` in the PPtr curve mapping table.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteKey {
    pub time: f32,
    pub mapping_index: usize,
    pub sprite_name: String,
}

/// A decoded sprite-swap clip, in staging terms.
#[derive(Clone, Debug, PartialEq)]
pub struct SpriteSwapClip {
    pub name: String,
    pub sample_rate: f32,
    /// The dense window: begin time and frame count declared
    /// by the dense-clip header.
    pub begin_time: f32,
    pub frame_count: u64,
    pub binding: SpriteBinding,
    /// The PPtr curve mapping table, in order (repeats kept).
    pub sprite_table: Vec<String>,
    /// The swap's keys, in stream order.
    pub keys: Vec<SpriteKey>,
}

impl SpriteSwapClip {
    /// The sprite sequence the swap steps through, in key
    /// order — the staging surface a title consumes.
    pub fn sprite_sequence(&self) -> Vec<&str> {
        self.keys.iter().map(|k| k.sprite_name.as_str()).collect()
    }
}

fn field<'a>(doc: &'a Value, name: &str) -> Result<&'a Value, IngestError> {
    doc.get(name).ok_or_else(|| {
        IngestError::new(
            "missing_field",
            format!("unity-streamed-clip document has no field {name}"),
        )
    })
}

fn as_u64(v: &Value, name: &str) -> Result<u64, IngestError> {
    v.as_u64().ok_or_else(|| {
        IngestError::new("bad_field", format!("field {name} is not an unsigned integer"))
    })
}

fn as_i64(v: &Value, name: &str) -> Result<i64, IngestError> {
    v.as_i64().ok_or_else(|| {
        IngestError::new("bad_field", format!("field {name} is not an integer"))
    })
}

fn as_f32(v: &Value, name: &str) -> Result<f32, IngestError> {
    v.as_f64().map(|f| f as f32).ok_or_else(|| {
        IngestError::new("bad_field", format!("field {name} is not a number"))
    })
}

/// Decodes one `unity-streamed-clip/1` document into a
/// [`SpriteSwapClip`]. Every refusal is typed and names its
/// cause; a dense-float clip refuses as its own storage class.
pub fn decode_sprite_swap_clip(doc: &Value) -> Result<SpriteSwapClip, IngestError> {
    let format = field(doc, "format")?.as_str().unwrap_or_default();
    if format != FORMAT {
        return Err(IngestError::new(
            "unsupported_format",
            format!("expected a {FORMAT} document, got {format:?}"),
        ));
    }
    let name = field(doc, "name")?
        .as_str()
        .ok_or_else(|| IngestError::new("bad_field", "field name is not a string"))?
        .to_string();
    let sample_rate = as_f32(field(doc, "sample_rate")?, "sample_rate")?;

    // Storage-class gate, first: a dense header that declares
    // float curves is the dense-float storage class, not this
    // one. Refuse by name; never reinterpret its samples.
    let dense = field(doc, "dense_clip")?;
    let dense_curve_count = as_u64(field(dense, "curve_count")?, "dense_clip.curve_count")?;
    if dense_curve_count > 0 {
        return Err(IngestError::new(
            "dense_float_storage",
            format!(
                "clip {name}: dense-float storage class (dense header declares \
                 {dense_curve_count} float curves); this decoder serves streamed/PPtr \
                 sprite-swap clips only"
            ),
        ));
    }
    let frame_count = as_u64(field(dense, "frame_count")?, "dense_clip.frame_count")?;
    let begin_time = as_f32(field(dense, "begin_time")?, "dense_clip.begin_time")?;

    // The binding table: exactly one PPtr binding is this
    // class's shape (multi-renderer swaps are a wider class
    // and refuse by name rather than decode partially).
    let bindings = field(doc, "bindings")?
        .as_array()
        .ok_or_else(|| IngestError::new("bad_field", "field bindings is not an array"))?;
    let mut pptr: Option<SpriteBinding> = None;
    for (index, b) in bindings.iter().enumerate() {
        let is_pptr = b
            .get("is_pptr_curve")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if is_pptr {
            if pptr.is_some() {
                return Err(IngestError::new(
                    "multiple_pptr_bindings",
                    format!(
                        "clip {name}: more than one PPtr binding; multi-renderer \
                         sprite swaps are outside this decoder's class"
                    ),
                ));
            }
            pptr = Some(SpriteBinding {
                index,
                type_id: as_i64(field(b, "type_id")?, "bindings.type_id")?,
                path: as_i64(field(b, "path")?, "bindings.path")?,
                attribute: as_i64(field(b, "attribute")?, "bindings.attribute")?,
            });
        }
    }
    let binding = pptr.ok_or_else(|| {
        IngestError::new(
            "not_sprite_swap",
            format!("clip {name}: no PPtr binding; not a sprite-swap clip"),
        )
    })?;
    if binding.type_id != SPRITE_RENDERER_TYPE_ID {
        return Err(IngestError::new(
            "not_sprite_swap",
            format!(
                "clip {name}: PPtr binding type {} is not SpriteRenderer ({SPRITE_RENDERER_TYPE_ID})",
                binding.type_id
            ),
        ));
    }

    // The PPtr curve mapping table: sprite names in mapping
    // order. An unresolved entry refuses by name — a swap step
    // to an unnamed sprite is not decodable, not skippable.
    let mapping = field(doc, "pptr_curve_mapping")?
        .as_array()
        .ok_or_else(|| {
            IngestError::new("bad_field", "field pptr_curve_mapping is not an array")
        })?;
    let mut sprite_table = Vec::with_capacity(mapping.len());
    for (i, entry) in mapping.iter().enumerate() {
        match entry.get("name").and_then(Value::as_str) {
            Some(n) => sprite_table.push(n.to_string()),
            None => {
                return Err(IngestError::new(
                    "unresolved_pptr_mapping",
                    format!("clip {name}: PPtr curve mapping {i} has no resolved sprite name"),
                ));
            }
        }
    }

    // The streamed keys. Frame grammar (verified word-exact
    // against the W12 control clips): [time bits u32][key
    // count u32][per key: curve index u32, three slope/coeff
    // words, value f32 bits]. The head frame's time is the
    // -FLT_MAX sentinel and its keys hold at begin_time; the
    // +inf tail frame carries no keys and closes the stream.
    let streamed = field(doc, "streamed_clip")?;
    let data_value = field(streamed, "data")?
        .as_array()
        .ok_or_else(|| IngestError::new("bad_field", "streamed_clip.data is not an array"))?;
    let mut data = Vec::with_capacity(data_value.len());
    for v in data_value {
        let w = as_u64(v, "streamed_clip.data[]")?;
        data.push(u32::try_from(w).map_err(|_| {
            IngestError::new("bad_field", "streamed_clip.data holds a word above u32")
        })?);
    }
    let mut keys = Vec::new();
    let mut off = 0usize;
    let mut saw_tail = false;
    while off < data.len() {
        if off + 2 > data.len() {
            return Err(IngestError::new(
                "truncated_streamed_data",
                format!("clip {name}: streamed data ends mid-frame at word {off}"),
            ));
        }
        let time_bits = data[off];
        let key_count = data[off + 1] as usize;
        let frame_words = 2 + 5 * key_count;
        if off + frame_words > data.len() {
            return Err(IngestError::new(
                "truncated_streamed_data",
                format!(
                    "clip {name}: frame at word {off} declares {key_count} keys \
                     but the stream ends early"
                ),
            ));
        }
        let time = if time_bits == HEAD_SENTINEL_BITS {
            begin_time
        } else if time_bits == TAIL_SENTINEL_BITS {
            if key_count != 0 {
                return Err(IngestError::new(
                    "malformed_streamed_data",
                    format!("clip {name}: the +inf tail frame carries {key_count} keys"),
                ));
            }
            saw_tail = true;
            off += frame_words;
            break;
        } else {
            f32::from_bits(time_bits)
        };
        for k in 0..key_count {
            let base = off + 2 + 5 * k;
            let curve_index = data[base] as usize;
            if curve_index != binding.index {
                // Another curve's key (a float channel sharing
                // the stream): not this swap's surface; skip.
                continue;
            }
            let value = f32::from_bits(data[base + 4]);
            if value.fract() != 0.0 || value < 0.0 {
                return Err(IngestError::new(
                    "malformed_streamed_data",
                    format!(
                        "clip {name}: PPtr key value {value} is not a mapping index"
                    ),
                ));
            }
            let mapping_index = value as usize;
            let sprite_name = sprite_table.get(mapping_index).cloned().ok_or_else(|| {
                IngestError::new(
                    "mapping_out_of_range",
                    format!(
                        "clip {name}: PPtr key names mapping {mapping_index}, \
                         the table holds {} entries",
                        sprite_table.len()
                    ),
                )
            })?;
            keys.push(SpriteKey {
                time,
                mapping_index,
                sprite_name,
            });
        }
        off += frame_words;
    }
    if !saw_tail || off != data.len() {
        return Err(IngestError::new(
            "truncated_streamed_data",
            format!(
                "clip {name}: streamed data does not end on the +inf tail frame \
                 (consumed {off} of {} words)",
                data.len()
            ),
        ));
    }
    if keys.is_empty() {
        return Err(IngestError::new(
            "not_sprite_swap",
            format!("clip {name}: the PPtr curve carries no keys"),
        ));
    }

    Ok(SpriteSwapClip {
        name,
        sample_rate,
        begin_time,
        frame_count,
        binding,
        sprite_table,
        keys,
    })
}
