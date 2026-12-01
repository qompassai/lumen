//! The `lumen-style-table/1` document model and its
//! field-strict parser.
//!
//! A style table holds **named styles** — the colour (or
//! texture reference) lives in the table, and 2D elements
//! carry only the style's ID. Editing a style therefore
//! recolors every element that references it, across every
//! asset the table governs: the "repaint 2,000 frames by
//! changing one swatch" property of the OpenToonz palette
//! model (§2.9 of the adaptation inventory), carried as
//! estate data.
//!
//! Two scopes exist, and they are distinct document kinds,
//! not a flag day: a **studio** table is shared across the
//! scenes and assets of a production; a **scene** table
//! belongs to one scene. Resolution layers scene over
//! studio — a scene style shadows a studio style of the
//! same ID — so a production-wide change is one studio edit
//! and a shot-specific deviation is one scene entry.
//!
//! A colour style may carry an **animation curve**: keyframed
//! colours over frames. The curve is data; resolving the
//! style at a frame is a pure function (piecewise-linear
//! between keys, held outside the key range). A sky darkens
//! over a shot by animating its style, not by repainting.
//!
//! Nothing is repaired, dropped, or clamped: invalid input
//! is a typed [`StyleError`] carrying the `STY-*` code
//! vocabulary, and checks run in a fixed order so the
//! reported error is deterministic.

use std::collections::BTreeMap;
use std::fmt;

use serde_json::Value;

use crate::canonical::{sha256_hex, to_canonical_json};

/// The format stamp. This constant is the one match site for
/// the token; every comparison goes through it.
pub const STYLE_TABLE_FORMAT: &str = "lumen-style-table/1";
/// Maximum document size, in bytes.
pub const DOCUMENT_BYTES_MAX: usize = 4_194_304;
/// Maximum styles in one table.
pub const STYLES_MAX: usize = 1024;
/// Maximum keys in one style's animation curve.
pub const CURVE_KEYS_MAX: usize = 512;
/// Maximum absolute frame a curve key may name.
pub const FRAME_ABS_MAX: i64 = 36_000;
/// Maximum style id length, in bytes (the vector level's
/// palette bound, so an id is valid in both formats).
pub const ID_BYTES_MAX: usize = 64;
/// Maximum table name length, in bytes.
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum texture reference length, in bytes.
pub const TEXTURE_REF_BYTES_MAX: usize = 128;

/// A typed refusal. `code` is the stable `STY-*` vocabulary;
/// `message` names the offending field or id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StyleError {
    /// Stable error code (`STY-*`).
    pub code: &'static str,
    /// Human-readable detail naming the offending field/id.
    pub message: String,
}

impl fmt::Display for StyleError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for StyleError {}

/// Result alias for style-table operations.
pub type StyleResult<T> = Result<T, StyleError>;

fn err(code: &'static str, message: impl Into<String>) -> StyleError {
    StyleError {
        code,
        message: message.into(),
    }
}

/// Which production scope a table belongs to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    /// Shared across the scenes/assets of a production.
    Studio,
    /// Belongs to one scene; shadows studio styles by ID.
    Scene,
}

impl Scope {
    /// The document token for this scope.
    pub fn as_str(&self) -> &'static str {
        match self {
            Scope::Studio => "studio",
            Scope::Scene => "scene",
        }
    }
}

/// One key of an animation curve: the style's colour at
/// `frame`. Between keys the colour is piecewise-linear;
/// outside the key range the nearest key's colour holds.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurveKey {
    /// Frame this key sits on.
    pub frame: i64,
    /// RGBA colour, each component in `[0, 1]`.
    pub color: [f64; 4],
}

/// What a style names: a colour (optionally animated) or a
/// texture reference.
#[derive(Debug, Clone, PartialEq)]
pub enum StyleKind {
    /// A flat RGBA colour, optionally keyframed over time.
    Color {
        /// The colour at rest (the value when no curve is
        /// present; curves carry their own keys).
        color: [f64; 4],
        /// The animation curve, when the style is animated.
        curve: Option<Vec<CurveKey>>,
    },
    /// A reference to a texture asset, by ID. Texture styles
    /// are not animatable in `/1`.
    Texture {
        /// The referenced texture asset's ID.
        texture: String,
    },
}

/// One named style in a table.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleDef {
    /// Style id (unique within the table).
    pub id: String,
    /// What the style names.
    pub kind: StyleKind,
}

/// A style resolved at a frame: the value an element
/// referencing the style actually paints with.
#[derive(Debug, Clone, PartialEq)]
pub enum ResolvedStyle {
    /// An RGBA colour, each component in `[0, 1]`.
    Color([f64; 4]),
    /// A texture asset ID.
    Texture(String),
}

/// A parsed, validated style table.
#[derive(Debug, Clone, PartialEq)]
pub struct StyleTable {
    /// Table name.
    pub name: String,
    /// The table's production scope.
    pub scope: Scope,
    /// Styles, in document order.
    pub styles: Vec<StyleDef>,
    document: Value,
}

impl StyleTable {
    /// Parses and validates a style-table document.
    /// Field-strict: unknown fields are refused, never
    /// ignored.
    pub fn parse(text: &str) -> StyleResult<StyleTable> {
        if text.len() > DOCUMENT_BYTES_MAX {
            return Err(err("STY-204", "document exceeds the byte bound"));
        }
        let document: Value = serde_json::from_str(text)
            .map_err(|e| err("STY-101", format!("document is not valid JSON: {e}")))?;
        let root = document
            .as_object()
            .ok_or_else(|| err("STY-101", "document root is not an object"))?;
        check_fields(root, &["format", "name", "scope", "styles"], "document")?;

        let format = root
            .get("format")
            .and_then(Value::as_str)
            .ok_or_else(|| err("STY-101", "format is missing or not a string"))?;
        if format != STYLE_TABLE_FORMAT {
            return Err(err(
                "STY-102",
                format!("format stamp is {format:?}, not {STYLE_TABLE_FORMAT:?}"),
            ));
        }
        let name = root
            .get("name")
            .and_then(Value::as_str)
            .ok_or_else(|| err("STY-101", "name is missing or not a string"))?
            .to_string();
        if name.is_empty() || name.len() > NAME_BYTES_MAX {
            return Err(err("STY-101", "name is empty or over the byte bound"));
        }
        let scope = match root.get("scope").and_then(Value::as_str) {
            Some("studio") => Scope::Studio,
            Some("scene") => Scope::Scene,
            other => {
                return Err(err(
                    "STY-101",
                    format!("scope is {other:?}, not \"studio\" or \"scene\""),
                ));
            }
        };

        let styles_raw = root
            .get("styles")
            .and_then(Value::as_array)
            .ok_or_else(|| err("STY-101", "styles is missing or not an array"))?;
        if styles_raw.len() > STYLES_MAX {
            return Err(err("STY-204", "table exceeds the style bound"));
        }
        let mut styles: Vec<StyleDef> = Vec::new();
        for (index, raw) in styles_raw.iter().enumerate() {
            let style = parse_style(raw, index)?;
            if styles.iter().any(|s: &StyleDef| s.id == style.id) {
                return Err(err("STY-202", format!("duplicate style id {:?}", style.id)));
            }
            styles.push(style);
        }

        Ok(StyleTable {
            name,
            scope,
            styles,
            document,
        })
    }

    /// The style definition an id names in this table.
    pub fn get(&self, id: &str) -> Option<&StyleDef> {
        self.styles.iter().find(|s| s.id == id)
    }

    /// Whether this table carries the id at all.
    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    /// Resolves an id against this table alone at `frame`.
    /// Resolution is a pure function of (table, id, frame).
    pub fn resolve(&self, id: &str, frame: i64) -> StyleResult<ResolvedStyle> {
        let style = self.get(id).ok_or_else(|| {
            err(
                "STY-201",
                format!("style id {id:?} is not in table {:?}", self.name),
            )
        })?;
        Ok(evaluate(style, frame))
    }

    /// The document in canonical byte form. Two parses of
    /// the same document produce byte-identical canonical
    /// forms.
    pub fn to_canonical_json(&self) -> String {
        to_canonical_json(&self.document)
    }

    /// SHA-256 of the canonical byte form — the table's
    /// freeze identity.
    pub fn document_hash(&self) -> String {
        sha256_hex(self.to_canonical_json().as_bytes())
    }

    /// Freezes the table: its canonical byte form plus the
    /// hash over exactly those bytes. Parsing has already
    /// validated every style, so freezing is total — the
    /// freeze gate for *elements* is the resolver census,
    /// which is where an unknown reference fails loudly.
    pub fn freeze(&self) -> FrozenTable {
        FrozenTable {
            canonical: self.to_canonical_json(),
            hash: self.document_hash(),
        }
    }
}

/// A frozen style table: canonical bytes + their hash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FrozenTable {
    /// The table document in canonical byte form.
    pub canonical: String,
    /// SHA-256 of `canonical`.
    pub hash: String,
}

/// Evaluates one style at a frame. Pure: same style, same
/// frame, same value, on any platform — the interpolation
/// is plain `f64` arithmetic in a fixed operation order.
fn evaluate(style: &StyleDef, frame: i64) -> ResolvedStyle {
    match &style.kind {
        StyleKind::Texture { texture } => ResolvedStyle::Texture(texture.clone()),
        StyleKind::Color { color, curve } => match curve {
            None => ResolvedStyle::Color(*color),
            Some(keys) => ResolvedStyle::Color(evaluate_curve(keys, frame)),
        },
    }
}

fn evaluate_curve(keys: &[CurveKey], frame: i64) -> [f64; 4] {
    debug_assert!(!keys.is_empty());
    if frame <= keys[0].frame {
        return keys[0].color;
    }
    let last = keys[keys.len() - 1];
    if frame >= last.frame {
        return last.color;
    }
    for pair in keys.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if frame >= a.frame && frame <= b.frame {
            let t = (frame - a.frame) as f64 / (b.frame - a.frame) as f64;
            let mut out = [0.0f64; 4];
            for (c, slot) in out.iter_mut().enumerate() {
                *slot = a.color[c] + (b.color[c] - a.color[c]) * t;
            }
            return out;
        }
    }
    last.color
}

/// Layered resolution over a scene table and a studio
/// table: the scene table shadows the studio table by ID.
/// Either layer may be absent.
#[derive(Debug, Clone, Copy, Default)]
pub struct Resolver<'a> {
    scene: Option<&'a StyleTable>,
    studio: Option<&'a StyleTable>,
}

impl<'a> Resolver<'a> {
    /// Builds a resolver from the scene and studio layers
    /// (either may be `None`).
    pub fn new(scene: Option<&'a StyleTable>, studio: Option<&'a StyleTable>) -> Resolver<'a> {
        Resolver { scene, studio }
    }

    /// Which scope supplies an id, if any does.
    pub fn scope_of(&self, id: &str) -> Option<Scope> {
        if let Some(scene) = self.scene
            && scene.contains(id)
        {
            return Some(Scope::Scene);
        }
        if let Some(studio) = self.studio
            && studio.contains(id)
        {
            return Some(Scope::Studio);
        }
        None
    }

    /// Whether any layer carries the id.
    pub fn contains(&self, id: &str) -> bool {
        self.scope_of(id).is_some()
    }

    /// Resolves an id at `frame`, scene layer first. An id
    /// no layer carries is a typed `STY-201` refusal naming
    /// the id — never a default colour.
    pub fn resolve(&self, id: &str, frame: i64) -> StyleResult<ResolvedStyle> {
        if let Some(scene) = self.scene
            && scene.contains(id)
        {
            return scene.resolve(id, frame);
        }
        if let Some(studio) = self.studio
            && studio.contains(id)
        {
            return studio.resolve(id, frame);
        }
        Err(err(
            "STY-201",
            format!("style id {id:?} resolves in neither the scene nor the studio table"),
        ))
    }

    /// The freeze census over a set of style references:
    /// every reference must resolve in some layer, or the
    /// census refuses with `STY-201` naming the first
    /// unresolved id (references are checked in the order
    /// given, so the refusal is deterministic). This is the
    /// freeze-time gate — an element referencing an unknown
    /// style ID fails the freeze loudly here, before any
    /// frame is produced.
    pub fn freeze_census(&self, references: &[&str]) -> StyleResult<Census> {
        let mut census = Census {
            checked: 0,
            from_scene: 0,
            from_studio: 0,
        };
        for id in references {
            match self.scope_of(id) {
                Some(Scope::Scene) => census.from_scene += 1,
                Some(Scope::Studio) => census.from_studio += 1,
                None => {
                    return Err(err(
                        "STY-201",
                        format!("freeze census: style id {id:?} resolves in no table"),
                    ));
                }
            }
            census.checked += 1;
        }
        Ok(census)
    }
}

/// The outcome of a freeze census: how many references were
/// checked and which scope supplied each.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Census {
    /// References checked (all resolved).
    pub checked: usize,
    /// References supplied by the scene table.
    pub from_scene: usize,
    /// References supplied by the studio table.
    pub from_studio: usize,
}

fn parse_style(raw: &Value, index: usize) -> StyleResult<StyleDef> {
    let at = format!("styles[{index}]");
    let obj = raw
        .as_object()
        .ok_or_else(|| err("STY-101", format!("{at} is not an object")))?;
    let kind = obj
        .get("kind")
        .and_then(Value::as_str)
        .ok_or_else(|| err("STY-101", format!("{at}.kind is missing or not a string")))?;
    // The field set is kind-dependent; the closed set is
    // checked against the union here and per-kind below.
    for key in obj.keys() {
        if !["color", "curve", "id", "kind", "texture"].contains(&key.as_str()) {
            return Err(err(
                "STY-101",
                format!("{at} carries unknown field {key:?}"),
            ));
        }
    }
    let id = obj
        .get("id")
        .and_then(Value::as_str)
        .ok_or_else(|| err("STY-101", format!("{at}.id is missing or not a string")))?
        .to_string();
    if id.is_empty() || id.len() > ID_BYTES_MAX {
        return Err(err(
            "STY-101",
            format!("{at}.id is empty or over the byte bound"),
        ));
    }
    let kind = match kind {
        "color" => {
            if obj.contains_key("texture") {
                return Err(err(
                    "STY-101",
                    format!("{at} is a color style but carries texture"),
                ));
            }
            let color = parse_color(obj.get("color"), &at)?;
            let curve = match obj.get("curve") {
                None => None,
                Some(raw_curve) => Some(parse_curve(raw_curve, &at)?),
            };
            StyleKind::Color { color, curve }
        }
        "texture" => {
            if obj.contains_key("color") || obj.contains_key("curve") {
                return Err(err(
                    "STY-101",
                    format!("{at} is a texture style but carries color/curve"),
                ));
            }
            let texture = obj
                .get("texture")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    err(
                        "STY-101",
                        format!("{at}.texture is missing or not a string"),
                    )
                })?
                .to_string();
            if texture.is_empty() || texture.len() > TEXTURE_REF_BYTES_MAX {
                return Err(err(
                    "STY-203",
                    format!("{at}.texture is empty or over the byte bound"),
                ));
            }
            StyleKind::Texture { texture }
        }
        other => {
            return Err(err(
                "STY-101",
                format!("{at}.kind is {other:?}, not \"color\" or \"texture\""),
            ));
        }
    };
    Ok(StyleDef { id, kind })
}

fn parse_color(raw: Option<&Value>, at: &str) -> StyleResult<[f64; 4]> {
    let arr = raw
        .and_then(Value::as_array)
        .ok_or_else(|| err("STY-101", format!("{at}.color is missing or not an array")))?;
    if arr.len() != 4 {
        return Err(err(
            "STY-205",
            format!("{at}.color must have exactly 4 components"),
        ));
    }
    let mut color = [0.0f64; 4];
    for (c, component) in arr.iter().enumerate() {
        let v = component
            .as_f64()
            .ok_or_else(|| err("STY-205", format!("{at}.color[{c}] is not a number")))?;
        if !v.is_finite() || !(0.0..=1.0).contains(&v) {
            return Err(err(
                "STY-205",
                format!("{at}.color[{c}] = {v} is outside [0, 1]"),
            ));
        }
        color[c] = v;
    }
    Ok(color)
}

fn parse_curve(raw: &Value, at: &str) -> StyleResult<Vec<CurveKey>> {
    let obj = raw
        .as_object()
        .ok_or_else(|| err("STY-101", format!("{at}.curve is not an object")))?;
    check_fields(obj, &["keys"], &format!("{at}.curve"))?;
    let keys_raw = obj.get("keys").and_then(Value::as_array).ok_or_else(|| {
        err(
            "STY-101",
            format!("{at}.curve.keys is missing or not an array"),
        )
    })?;
    if keys_raw.len() < 2 {
        return Err(err(
            "STY-203",
            format!(
                "{at}.curve has {} keys; an animation curve needs at least 2",
                keys_raw.len()
            ),
        ));
    }
    if keys_raw.len() > CURVE_KEYS_MAX {
        return Err(err("STY-204", format!("{at}.curve exceeds the key bound")));
    }
    let mut keys: Vec<CurveKey> = Vec::new();
    for (k, raw_key) in keys_raw.iter().enumerate() {
        let kat = format!("{at}.curve.keys[{k}]");
        let key_obj = raw_key
            .as_object()
            .ok_or_else(|| err("STY-101", format!("{kat} is not an object")))?;
        check_fields(key_obj, &["color", "frame"], &kat)?;
        let frame_value = key_obj
            .get("frame")
            .ok_or_else(|| err("STY-101", format!("{kat}.frame is missing")))?;
        let frame = frame_value
            .as_i64()
            .ok_or_else(|| err("STY-203", format!("{kat}.frame is not an integer frame")))?;
        if frame.abs() > FRAME_ABS_MAX {
            return Err(err(
                "STY-203",
                format!("{kat}.frame = {frame} is outside the frame bound"),
            ));
        }
        if let Some(prev) = keys.last()
            && frame <= prev.frame
        {
            return Err(err(
                "STY-203",
                format!(
                    "{kat}.frame = {frame} does not strictly increase after {}",
                    prev.frame
                ),
            ));
        }
        let color = parse_color(key_obj.get("color"), &kat)?;
        keys.push(CurveKey { frame, color });
    }
    Ok(keys)
}

fn check_fields(
    obj: &serde_json::Map<String, Value>,
    allowed: &[&str],
    at: &str,
) -> StyleResult<()> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(err(
                "STY-101",
                format!("{at} carries unknown field {key:?}"),
            ));
        }
    }
    Ok(())
}

/// Builds a document `Value` from a typed table — the
/// authoring path for code-authored tables. The result is
/// re-parsed by [`StyleTable::parse`] in tests, so authored
/// and loaded tables meet at the same validation gate.
pub fn table_to_value(name: &str, scope: Scope, styles: &[StyleDef]) -> Value {
    let mut root = BTreeMap::new();
    root.insert("format".to_string(), Value::from(STYLE_TABLE_FORMAT));
    root.insert("name".to_string(), Value::from(name));
    root.insert("scope".to_string(), Value::from(scope.as_str()));
    root.insert(
        "styles".to_string(),
        Value::Array(
            styles
                .iter()
                .map(|style| {
                    let mut obj = serde_json::Map::new();
                    obj.insert("id".to_string(), Value::from(style.id.clone()));
                    match &style.kind {
                        StyleKind::Color { color, curve } => {
                            obj.insert("kind".to_string(), Value::from("color"));
                            obj.insert(
                                "color".to_string(),
                                Value::Array(color.iter().map(|c| Value::from(*c)).collect()),
                            );
                            if let Some(keys) = curve {
                                let mut curve_obj = serde_json::Map::new();
                                curve_obj.insert(
                                    "keys".to_string(),
                                    Value::Array(
                                        keys.iter()
                                            .map(|key| {
                                                let mut key_obj = serde_json::Map::new();
                                                key_obj.insert(
                                                    "color".to_string(),
                                                    Value::Array(
                                                        key.color
                                                            .iter()
                                                            .map(|c| Value::from(*c))
                                                            .collect(),
                                                    ),
                                                );
                                                key_obj.insert(
                                                    "frame".to_string(),
                                                    Value::from(key.frame),
                                                );
                                                Value::Object(key_obj)
                                            })
                                            .collect(),
                                    ),
                                );
                                obj.insert("curve".to_string(), Value::Object(curve_obj));
                            }
                        }
                        StyleKind::Texture { texture } => {
                            obj.insert("kind".to_string(), Value::from("texture"));
                            obj.insert("texture".to_string(), Value::from(texture.clone()));
                        }
                    }
                    Value::Object(obj)
                })
                .collect(),
        ),
    );
    Value::Object(root.into_iter().collect())
}
