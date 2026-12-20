//! Meister project-spine registration for sprite-motion assets.
//!
//! The design of record (ADAPTATION-DESIGN §7) registers sprite
//! assets on the meister spine as manifest entries of kind
//! `sprite-motion`, carrying the rig/art/frozen-clip hashes, the
//! content label, and the freeze-chain provenance, so any shipped
//! sprite can be walked back to exactly the performance or authoring
//! that produced it. This module is the manifest schema + validation;
//! the meister host stores entries of exactly this shape.

use crate::json::{Value, parse, write_compact};
use crate::sha256::sha256;
use crate::{CoreError, CoreResult};

/// Content label carried on every registration (Bloch lane law: the
/// label decides which registry home an entry may live in).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentLabel {
    /// Safe-for-work mechanism/SFW asset homes (lumen side).
    Sfw,
    /// NSFW asset homes (torogao side only).
    Nsfw,
}

impl ContentLabel {
    /// The manifest tag.
    #[must_use]
    pub fn tag(self) -> &'static str {
        match self {
            ContentLabel::Sfw => "sfw",
            ContentLabel::Nsfw => "nsfw",
        }
    }

    /// Parse a manifest tag.
    pub fn from_tag(tag: &str) -> CoreResult<Self> {
        match tag {
            "sfw" => Ok(ContentLabel::Sfw),
            "nsfw" => Ok(ContentLabel::Nsfw),
            other => Err(CoreError::Shape(format!(
                "registration: unknown content label {other:?}"
            ))),
        }
    }
}

/// One `sprite-motion` manifest entry (DESIGN §7 shape).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Registration {
    /// The character this entry registers assets for.
    pub character_id: String,
    /// SHA-256 (hex) of the rig's canonical form.
    pub rig_hash: String,
    /// SHA-256 (hex) of each source-art artefact, in intake order.
    pub art_hashes: Vec<String>,
    /// SHA-256 (hex) of each frozen clip, in bank order.
    pub frozen_clip_hashes: Vec<String>,
    /// Content label; decides the registry home.
    pub content_label: ContentLabel,
    /// Freeze-chain provenance: candidate source, intake settings,
    /// freeze quantum + spec hash, as free text recorded at freeze.
    pub provenance: String,
}

/// SHA-256 of `data`, lowercase hex — the manifest hash form.
#[must_use]
pub fn hash_hex(data: &[u8]) -> String {
    sha256(data).iter().map(|b| format!("{b:02x}")).collect()
}

fn is_hash_hex(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
}

fn refusal(message: String) -> CoreError {
    CoreError::Shape(format!("registration: {message}"))
}

impl Registration {
    /// Build an entry, refusing malformed hashes or an empty
    /// character id by name. An entry with no frozen clips is a
    /// rig-only registration and is permitted; an entry with no art
    /// and no clips registers nothing and is refused.
    pub fn new(
        character_id: impl Into<String>,
        rig_hash: impl Into<String>,
        art_hashes: Vec<String>,
        frozen_clip_hashes: Vec<String>,
        content_label: ContentLabel,
        provenance: impl Into<String>,
    ) -> CoreResult<Self> {
        let character_id = character_id.into();
        let rig_hash = rig_hash.into();
        if character_id.trim().is_empty() {
            return Err(refusal("character_id is empty".into()));
        }
        if !is_hash_hex(&rig_hash) {
            return Err(refusal(format!(
                "rig_hash is not a sha256 hex digest: {rig_hash:?}"
            )));
        }
        for h in art_hashes.iter().chain(&frozen_clip_hashes) {
            if !is_hash_hex(h) {
                return Err(refusal(format!("hash is not a sha256 hex digest: {h:?}")));
            }
        }
        if art_hashes.is_empty() && frozen_clip_hashes.is_empty() {
            return Err(refusal("entry registers no art and no frozen clips".into()));
        }
        Ok(Registration {
            character_id,
            rig_hash,
            art_hashes,
            frozen_clip_hashes,
            content_label,
            provenance: provenance.into(),
        })
    }

    /// The manifest JSON value: `{kind: "sprite-motion", ...}`.
    #[must_use]
    pub fn to_value(&self) -> Value {
        let art: Vec<Value> = self
            .art_hashes
            .iter()
            .map(|h| Value::Str(h.clone()))
            .collect();
        let clips: Vec<Value> = self
            .frozen_clip_hashes
            .iter()
            .map(|h| Value::Str(h.clone()))
            .collect();
        Value::Obj(vec![
            ("kind".into(), Value::Str("sprite-motion".into())),
            ("character_id".into(), Value::Str(self.character_id.clone())),
            ("rig_hash".into(), Value::Str(self.rig_hash.clone())),
            ("art_hashes".into(), Value::Arr(art)),
            ("frozen_clip_hashes".into(), Value::Arr(clips)),
            (
                "content_label".into(),
                Value::Str(self.content_label.tag().into()),
            ),
            ("provenance".into(), Value::Str(self.provenance.clone())),
        ])
    }

    /// The manifest JSON text.
    #[must_use]
    pub fn to_json(&self) -> String {
        write_compact(&self.to_value())
    }

    /// Parse and validate a manifest entry. Any entry whose `kind`
    /// is not `sprite-motion` is refused, so a spine reader can scan
    /// a mixed manifest safely.
    pub fn from_json(text: &str) -> CoreResult<Self> {
        let value = parse(text)?;
        Self::from_value(&value)
    }

    /// Validate a parsed manifest value into an entry.
    pub fn from_value(value: &Value) -> CoreResult<Self> {
        let kind = value.get("kind").and_then(Value::as_str).unwrap_or("");
        if kind != "sprite-motion" {
            return Err(refusal(format!("kind is {kind:?}, not \"sprite-motion\"")));
        }
        let get_str = |key: &str| -> CoreResult<String> {
            value
                .get(key)
                .and_then(Value::as_str)
                .map(str::to_string)
                .ok_or_else(|| refusal(format!("{key} is missing or not a string")))
        };
        let get_hashes = |key: &str| -> CoreResult<Vec<String>> {
            let arr = value
                .get(key)
                .and_then(Value::as_arr)
                .ok_or_else(|| refusal(format!("{key} is missing or not an array")))?;
            arr.iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_string)
                        .ok_or_else(|| refusal(format!("{key} holds a non-string")))
                })
                .collect()
        };
        Registration::new(
            get_str("character_id")?,
            get_str("rig_hash")?,
            get_hashes("art_hashes")?,
            get_hashes("frozen_clip_hashes")?,
            ContentLabel::from_tag(&get_str("content_label")?)?,
            get_str("provenance")?,
        )
    }
}
