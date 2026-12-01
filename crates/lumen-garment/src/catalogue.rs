//! Template catalogues: a directory of template documents
//! under a versioned manifest (`template-catalogue/1`), in
//! the estate's wannier/cookbook template shape — versioned
//! manifests, bounded parameters, hashes. Operations: list,
//! get, validate, freeze-census. Every entry's freeze hash
//! is verified against the manifest on read: a tampered
//! template is a refusal (`GTM-FREEZE`), never a quiet pass.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::template::{GarmentError, GarmentResult, Template};

/// One manifest entry.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CatalogueEntry {
    pub id: String,
    /// The document format string (`garment-template/1` or
    /// `hair-template/1`).
    pub kind: String,
    /// Path relative to the catalogue directory.
    pub path: String,
    /// Canonical freeze hash of the document.
    pub sha256: String,
}

/// The freeze census: entry counts by kind plus the set of
/// external style-table ids referenced across the catalogue.
/// Style ids are reported, not resolved — style tables are
/// a separate document family (`lumen-style-table/1`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Census {
    pub entries: usize,
    pub garments: usize,
    pub hair: usize,
    pub style_ids: BTreeSet<String>,
}

/// An opened catalogue directory.
#[derive(Debug, Clone)]
pub struct Catalogue {
    dir: PathBuf,
    entries: Vec<CatalogueEntry>,
}

fn err_catalogue(msg: impl Into<String>) -> GarmentError {
    GarmentError::new("GTM-CATALOGUE", msg.into())
}

impl Catalogue {
    /// Opens a catalogue directory and parses its manifest.
    pub fn open(dir: &Path) -> GarmentResult<Catalogue> {
        let manifest_path = dir.join("catalogue.json");
        let text = std::fs::read_to_string(&manifest_path)
            .map_err(|e| err_catalogue(format!("cannot read {}: {e}", manifest_path.display())))?;
        let value: Value = serde_json::from_str(&text)
            .map_err(|e| err_catalogue(format!("catalogue.json is malformed: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| err_catalogue("catalogue.json: expected an object"))?;
        let mut keys: Vec<&String> = obj.keys().collect();
        keys.sort();
        for key in keys {
            if !["format", "version", "entries"].contains(&key.as_str()) {
                return Err(GarmentError::new(
                    "GTM-FIELD",
                    format!("catalogue.json: unknown field `{key}`"),
                ));
            }
        }
        let format = obj
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| err_catalogue("catalogue.json: missing string field `format`"))?;
        if format != "template-catalogue/1" {
            return Err(GarmentError::new(
                "GTM-FORMAT",
                format!("catalogue: format `{format}` is not template-catalogue/1"),
            ));
        }
        let entries_raw = obj
            .get("entries")
            .and_then(Value::as_array)
            .ok_or_else(|| err_catalogue("catalogue.json: missing array field `entries`"))?;
        let mut entries = Vec::new();
        for (i, raw) in entries_raw.iter().enumerate() {
            let ictx = format!("catalogue.entries[{i}]");
            let eobj = raw
                .as_object()
                .ok_or_else(|| err_catalogue(format!("{ictx}: expected an object")))?;
            let mut ekeys: Vec<&String> = eobj.keys().collect();
            ekeys.sort();
            for key in ekeys {
                if !["id", "kind", "path", "sha256"].contains(&key.as_str()) {
                    return Err(GarmentError::new(
                        "GTM-FIELD",
                        format!("{ictx}: unknown field `{key}`"),
                    ));
                }
            }
            let get_str = |field: &str| -> GarmentResult<String> {
                eobj.get(field)
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .ok_or_else(|| err_catalogue(format!("{ictx}: missing string field `{field}`")))
            };
            let entry = CatalogueEntry {
                id: get_str("id")?,
                kind: get_str("kind")?,
                path: get_str("path")?,
                sha256: get_str("sha256")?,
            };
            if entry.kind != "garment-template/1" && entry.kind != "hair-template/1" {
                return Err(GarmentError::new(
                    "GTM-FORMAT",
                    format!("{ictx}: kind `{}` is not a template format", entry.kind),
                ));
            }
            if entries.iter().any(|e: &CatalogueEntry| e.id == entry.id) {
                return Err(GarmentError::new(
                    "GTM-ID",
                    format!("{ictx}: duplicate catalogue id `{}`", entry.id),
                ));
            }
            entries.push(entry);
        }
        // Entries are stored sorted by id, so list output is
        // stable regardless of manifest authoring order.
        entries.sort_by(|a, b| a.id.cmp(&b.id));
        Ok(Catalogue {
            dir: dir.to_path_buf(),
            entries,
        })
    }

    pub fn entries(&self) -> &[CatalogueEntry] {
        &self.entries
    }

    pub fn entry(&self, id: &str) -> GarmentResult<&CatalogueEntry> {
        self.entries
            .iter()
            .find(|e| e.id == id)
            .ok_or_else(|| err_catalogue(format!("no catalogue entry with id `{id}`")))
    }

    /// Reads, parses, and freeze-verifies one entry.
    pub fn get(&self, id: &str) -> GarmentResult<Template> {
        let entry = self.entry(id)?.clone();
        let path = self.dir.join(&entry.path);
        let text = std::fs::read_to_string(&path).map_err(|e| {
            err_catalogue(format!("entry `{id}`: cannot read {}: {e}", path.display()))
        })?;
        let template = Template::parse(&text)?;
        if template.id() != entry.id {
            return Err(GarmentError::new(
                "GTM-ID",
                format!("entry `{id}`: document id is `{}`", template.id()),
            ));
        }
        if template.format() != entry.kind {
            return Err(GarmentError::new(
                "GTM-FORMAT",
                format!(
                    "entry `{id}`: document format is `{}`, manifest kind is `{}`",
                    template.format(),
                    entry.kind
                ),
            ));
        }
        let actual = template.freeze_sha256();
        if actual != entry.sha256 {
            return Err(GarmentError::new(
                "GTM-FREEZE",
                format!(
                    "entry `{id}`: freeze hash {actual} does not match the manifest's {}",
                    entry.sha256
                ),
            ));
        }
        Ok(template)
    }

    /// Parses and freeze-verifies every entry, returning the
    /// census. The first failure refuses the whole census,
    /// naming the entry.
    pub fn freeze_census(&self) -> GarmentResult<Census> {
        let mut census = Census {
            entries: 0,
            garments: 0,
            hair: 0,
            style_ids: BTreeSet::new(),
        };
        for entry in &self.entries {
            let template = self.get(&entry.id)?;
            census.entries += 1;
            match template {
                Template::Garment(_) => census.garments += 1,
                Template::Hair(_) => census.hair += 1,
            }
            for style_id in template.style_ids() {
                census.style_ids.insert(style_id);
            }
        }
        Ok(census)
    }

    /// Validate is the census: every entry parses
    /// field-strict and freeze-verifies.
    pub fn validate(&self) -> GarmentResult<Census> {
        self.freeze_census()
    }
}

/// Builds a manifest value for a set of (id, kind, path,
/// sha256) entries, sorted by id — the authoring surface for
/// catalogue manifests, so a hand-written manifest and a
/// generated one are the same data.
pub fn manifest_value(entries: &[CatalogueEntry]) -> Value {
    let mut sorted: Vec<&CatalogueEntry> = entries.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(&b.id));
    let mut root = Map::new();
    root.insert(
        "format".into(),
        Value::String("template-catalogue/1".into()),
    );
    root.insert("version".into(), serde_json::json!(1));
    root.insert(
        "entries".into(),
        Value::Array(
            sorted
                .iter()
                .map(|e| {
                    serde_json::json!({
                        "id": e.id, "kind": e.kind, "path": e.path, "sha256": e.sha256,
                    })
                })
                .collect(),
        ),
    );
    Value::Object(root)
}
