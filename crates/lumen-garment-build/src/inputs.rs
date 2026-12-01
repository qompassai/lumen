//! Input documents: parsing, dialect-aware freeze
//! verification (design §6), and identity checks. The builder
//! consumes only verified documents; every check refuses by
//! name.

use serde_json::Value;

use crate::canonical::{freeze_a, freeze_b, parse_exact, sha256_hex};
use crate::error::{GwbError, GwbResult};

/// The builder's versioned constants (`draft-constants/1`),
/// shipped with the crate and freeze-hashed into every fit
/// report.
pub struct Constants {
    pub doc: Value,
    pub freeze: String,
    pub ring_vertices: usize,
    pub ring_spacing_max_m: f64,
    pub clearance_m: f64,
    pub weld_tolerance_m: f64,
    pub seam_gap_bar_m: f64,
    pub glb_weld_grid_m: f64,
    pub scale_lo: f64,
    pub scale_hi: f64,
    pub scale_iterations: usize,
    pub scale_tolerance_m: f64,
    pub wrap_ratio_min: f64,
    /// Ordered (keyword, angle) pairs; first substring match
    /// on the lowercased panel name wins.
    pub aspect_keywords: Vec<(String, f64)>,
}

pub fn load_constants() -> GwbResult<Constants> {
    let text = include_str!("constants.json");
    let doc = parse_exact(text)?;
    let freeze = freeze_a(&doc);
    let get = |key: &str| -> GwbResult<f64> { f64_field(&doc, key, "draft-constants/1") };
    let bisection = doc
        .get("scale_bisection")
        .ok_or_else(|| GwbError::field("draft-constants/1: missing scale_bisection".into()))?;
    let mut aspect_keywords = Vec::new();
    for entry in arr_field(&doc, "aspect_keywords", "draft-constants/1")? {
        let m = str_field(entry, "match", "draft-constants/1 aspect_keywords")?;
        let a = f64_field(entry, "angle_rad", "draft-constants/1 aspect_keywords")?;
        aspect_keywords.push((m.to_string(), a));
    }
    Ok(Constants {
        freeze,
        ring_vertices: get("ring_vertices")? as usize,
        ring_spacing_max_m: get("ring_spacing_max_m")?,
        clearance_m: get("clearance_m")?,
        weld_tolerance_m: get("weld_tolerance_m")?,
        seam_gap_bar_m: get("seam_gap_bar_m")?,
        glb_weld_grid_m: get("glb_weld_grid_m")?,
        scale_lo: f64_field(bisection, "lo", "draft-constants/1 scale_bisection")?,
        scale_hi: f64_field(bisection, "hi", "draft-constants/1 scale_bisection")?,
        scale_iterations: f64_field(bisection, "iterations", "draft-constants/1 scale_bisection")?
            as usize,
        scale_tolerance_m: f64_field(
            bisection,
            "tolerance_m",
            "draft-constants/1 scale_bisection",
        )?,
        wrap_ratio_min: get("wrap_ratio_min")?,
        aspect_keywords,
        doc,
    })
}

/// A JSON document read from disk, with its file bytes' hash
/// and (once verified) the dialect its freeze verified under.
pub struct LoadedDoc {
    pub value: Value,
    pub file_sha256: String,
    pub dialect: &'static str,
    pub freeze: String,
}

/// Verify a document's freeze: try dialect A (correctly
/// rounded parse), then dialect B (the garment crates' native
/// parse + writer). `expected` is the freeze of record.
pub fn verify_freeze(text: &str, expected: &str, what: &str) -> GwbResult<LoadedDoc> {
    let file_sha256 = sha256_hex(text.as_bytes());
    if let Ok(value) = parse_exact(text) {
        let freeze = freeze_a(&value);
        if freeze == expected {
            return Ok(LoadedDoc {
                value,
                file_sha256,
                dialect: "A",
                freeze,
            });
        }
    }
    if let Ok(value) = serde_json::from_str::<Value>(text) {
        let freeze = freeze_b(&value);
        if freeze == expected {
            return Ok(LoadedDoc {
                value,
                file_sha256,
                dialect: "B",
                freeze,
            });
        }
    }
    Err(GwbError::freeze(format!(
        "{what}: freeze does not verify under dialect A or B (expected {expected})"
    )))
}

/// Parse a document whose freeze is not pinned by a caller:
/// the freeze is computed (dialect A) and returned for the
/// record. Used for the anchors adapter document when the
/// caller does not pin it.
pub fn load_unpinned(text: &str) -> GwbResult<LoadedDoc> {
    let value = parse_exact(text)?;
    let freeze = freeze_a(&value);
    Ok(LoadedDoc {
        file_sha256: sha256_hex(text.as_bytes()),
        dialect: "A",
        freeze,
        value,
    })
}

pub fn str_field<'a>(doc: &'a Value, key: &str, what: &str) -> GwbResult<&'a str> {
    doc.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| GwbError::field(format!("{what}: missing string field `{key}`")))
}

pub fn f64_field(doc: &Value, key: &str, what: &str) -> GwbResult<f64> {
    doc.get(key)
        .and_then(Value::as_f64)
        .ok_or_else(|| GwbError::field(format!("{what}: missing numeric field `{key}`")))
}

pub fn arr_field<'a>(doc: &'a Value, key: &str, what: &str) -> GwbResult<&'a Vec<Value>> {
    doc.get(key)
        .and_then(Value::as_array)
        .ok_or_else(|| GwbError::field(format!("{what}: missing array field `{key}`")))
}

/// One panel of a resolved document, with the sheet values
/// the builder drafts from.
#[derive(Debug, Clone)]
pub struct PanelSheet {
    pub name: String,
    pub material_slot: String,
    pub anchor_station: String,
    pub anchor_z_m: f64,
    pub circumference_m: Option<f64>,
    pub width_m: Option<f64>,
    pub height_m: f64,
}

/// A verified `resolved-garment/1` document.
pub struct ResolvedDoc {
    pub loaded: LoadedDoc,
    pub template_id: String,
    pub template_freeze: String,
    pub body_id: String,
    pub body_freeze: String,
    pub panels: Vec<PanelSheet>,
    /// Material slot → style id, in document order.
    pub materials: Vec<(String, String)>,
}

impl ResolvedDoc {
    pub fn parse(loaded: LoadedDoc) -> GwbResult<ResolvedDoc> {
        let doc = &loaded.value;
        let format = str_field(doc, "format", "resolved document")?;
        if format != "resolved-garment/1" {
            return Err(GwbError::new(
                "GWB-INPUT-KIND",
                format!(
                    "builder consumes resolved-garment/1 only; got `{format}` \
                     (a raw template must be resolved upstream, never re-resolved here)"
                ),
            ));
        }
        let template = doc
            .get("template")
            .ok_or_else(|| GwbError::field("resolved document: missing `template`".into()))?;
        let body = doc
            .get("body")
            .ok_or_else(|| GwbError::field("resolved document: missing `body`".into()))?;
        let mut materials = Vec::new();
        for entry in arr_field(doc, "materials", "resolved document")? {
            materials.push((
                str_field(entry, "slot", "resolved materials")?.to_string(),
                str_field(entry, "style", "resolved materials")?.to_string(),
            ));
        }
        let mut panels = Vec::new();
        for entry in arr_field(doc, "panels", "resolved document")? {
            let name = str_field(entry, "name", "resolved panel")?.to_string();
            panels.push(PanelSheet {
                material_slot: str_field(entry, "material", "resolved panel")?.to_string(),
                anchor_station: str_field(entry, "anchor_station", "resolved panel")?
                    .to_string(),
                anchor_z_m: f64_field(entry, "anchor_z_m", "resolved panel")?,
                circumference_m: entry.get("circumference_m").and_then(Value::as_f64),
                width_m: entry.get("width_m").and_then(Value::as_f64),
                height_m: f64_field(entry, "height_m", "resolved panel")?,
                name,
            });
        }
        Ok(ResolvedDoc {
            template_id: str_field(template, "id", "resolved template ref")?.to_string(),
            template_freeze: str_field(template, "sha256", "resolved template ref")?.to_string(),
            body_id: str_field(body, "id", "resolved body ref")?.to_string(),
            body_freeze: str_field(body, "sha256", "resolved body ref")?.to_string(),
            panels,
            materials,
            loaded,
        })
    }

    /// Style id for a panel's material slot.
    pub fn style_for(&self, slot: &str) -> GwbResult<&str> {
        self.materials
            .iter()
            .find(|(s, _)| s == slot)
            .map(|(_, style)| style.as_str())
            .ok_or_else(|| {
                GwbError::field(format!(
                    "resolved document: no material slot `{slot}`"
                ))
            })
    }
}

/// A verified `body-parameters/1` document.
pub struct BodyDoc {
    pub loaded: LoadedDoc,
    pub id: String,
}

impl BodyDoc {
    pub fn parse(loaded: LoadedDoc) -> GwbResult<BodyDoc> {
        let format = str_field(&loaded.value, "format", "body document")?;
        if format != "body-parameters/1" {
            return Err(GwbError::new(
                "GWB-INPUT-KIND",
                format!("expected body-parameters/1; got `{format}`"),
            ));
        }
        Ok(BodyDoc {
            id: str_field(&loaded.value, "id", "body document")?.to_string(),
            loaded,
        })
    }

    pub fn quantity(&self, key: &str) -> Option<f64> {
        self.loaded
            .value
            .get("quantities")
            .and_then(|q| q.get(key))
            .and_then(Value::as_f64)
    }

    /// `station_z` for a station, or the GWB-STATION-Z
    /// refusal naming the station (design §2.3 item 2).
    pub fn station_z(&self, station: &str, panel: &str) -> GwbResult<f64> {
        self.loaded
            .value
            .get("station_z")
            .and_then(|s| s.get(station))
            .and_then(Value::as_f64)
            .ok_or_else(|| {
                GwbError::new(
                    "GWB-STATION-Z",
                    format!(
                        "body `{}` carries no station_z for station `{station}` \
                         required by panel `{panel}`",
                        self.id
                    ),
                )
            })
    }
}

/// A verified `garment-anchors/1` adapter document.
pub struct AnchorsDoc {
    pub loaded: LoadedDoc,
    /// Panel name → (top_z_m, aspect_rad), either optional.
    pub panels: Vec<(String, Option<f64>, Option<f64>)>,
}

impl AnchorsDoc {
    pub fn parse(loaded: LoadedDoc) -> GwbResult<AnchorsDoc> {
        let format = str_field(&loaded.value, "format", "anchors document")?;
        if format != "garment-anchors/1" {
            return Err(GwbError::new(
                "GWB-INPUT-KIND",
                format!("expected garment-anchors/1; got `{format}`"),
            ));
        }
        let mut panels = Vec::new();
        for entry in arr_field(&loaded.value, "panels", "anchors document")? {
            panels.push((
                str_field(entry, "panel", "anchors panel")?.to_string(),
                entry.get("top_z_m").and_then(Value::as_f64),
                entry.get("aspect_rad").and_then(Value::as_f64),
            ));
        }
        Ok(AnchorsDoc { loaded, panels })
    }

    pub fn top_z(&self, panel: &str) -> Option<f64> {
        self.panels
            .iter()
            .find(|(n, _, _)| n == panel)
            .and_then(|(_, t, _)| *t)
    }

    pub fn aspect(&self, panel: &str) -> Option<f64> {
        self.panels
            .iter()
            .find(|(n, _, _)| n == panel)
            .and_then(|(_, _, a)| *a)
    }
}
