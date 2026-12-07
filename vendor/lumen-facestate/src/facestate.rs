//! Facestate — the expression authoring layer's production
//! home: `facestate-recipes/1` recipe tables over a
//! `fac-panel-census/1` panel census, and
//! `facestate-lipsync/1` baked per-line lip-sync assets with
//! their dumb deterministic player.
//!
//! This module is the in-tree Rust port of the F4 lane's
//! Python reference implementation (`facestate.py`, stdlib
//! only, gates (a)–(g) green on primo 2026-12-06; record:
//! character-method-census-20261206/followons/F4.md). The
//! Owner ruled the production home 2026-12-07: inside
//! `torogao-format` as shared-core, so torogao and lumen each
//! bundle this one implementation independently. This file is
//! lumen's bundle, lifted from torogao-format for the F4
//! in-engine hookup (2026-12-07): the body is unchanged apart
//! from the error type's name (`FacestateError` here, the
//! crate error there), and this crate's golden suite
//! re-proves the hashes of record over the same fixture
//! bytes, so drift between the bundles fails a gate. The port is
//! a translation, not a design: same checks, same problem
//! strings, same refusal messages, and — the carrying proof —
//! the same canonical hashes over the banked Wrenna fixture
//! (panel census `ebd0616f…`, baked line `bf96476e…`), proven
//! by `tests/facestate_golden.rs`.
//!
//! Byte form: the facestate formats hash and compare over
//! their own canonical JSON — the reference implementation's
//! canonical form (keys sorted, tight separators, non-ASCII
//! escaped as `\uXXXX`, floats in Python-repr shortest form).
//! That is deliberately NOT a host crate's general D-JSON
//! writer (torogao-format's `jsonfmt`): the formats' hashes of record were
//! minted under the reference form, and a freeze artefact's
//! byte discipline travels with the format, not the host
//! crate. [`canonical_json`] is that writer; it is public so
//! a bundling engine can mint and check hashes identically.
//!
//! Self-containment: this module depends only on `std` plus
//! the crate's existing `serde` / `serde_json` / `sha2`
//! dependencies. Nothing here names torogao-app or lumen-app
//! code, and nothing here carries game content — the Wrenna
//! panel and recipes in the golden suite are a test fixture,
//! not shipped content (Bloch: mechanism crosses, content
//! never).
//!
//! Declared port decisions, where the port knowingly differs
//! from the reference: (1) `rate_hz` is an integral number of
//! hertz (`u32`) — both estate bake rates are whole (30 Hz
//! fixture, 60 Hz viseme bake); the reference accepts any
//! JSON number. (2) [`player_sample`] refuses a negative or
//! non-finite sample time; the reference extrapolates and
//! wraps negative indices. Fail-closed wins. (3) A wrong
//! protocol order is a typed refusal here; the reference
//! asserts. (4) GLB census input is bounds-checked before
//! any slicing; the reference slices first.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::error::{FacestateError, FacestateResult};
use crate::limits::{
    FACESTATE_ANCHORS_PER_LINE_MAX, FACESTATE_BYTES_MAX, FACESTATE_KEYS_PER_LINE_MAX,
    FACESTATE_LINE_CHANNELS_MAX, FACESTATE_PANEL_CHANNELS_MAX, FACESTATE_RECIPES_MAX,
};

/// The panel census format token.
pub const PANEL_CENSUS_FORMAT: &str = "fac-panel-census/1";
/// The recipe table format token.
pub const RECIPES_FORMAT: &str = "facestate-recipes/1";
/// The baked lip-sync format token.
pub const LIPSYNC_FORMAT: &str = "facestate-lipsync/1";

/// Error code for named refusals of well-formed input.
const REFUSED: &str = "TG-FACESTATE-REFUSED";
/// Error code for malformed or out-of-bound input.
const MALFORMED: &str = "TG-FACESTATE-MALFORMED";

fn refused(message: impl Into<String>) -> FacestateError {
    FacestateError::new(REFUSED, message)
}

fn malformed(message: impl Into<String>) -> FacestateError {
    FacestateError::new(MALFORMED, message)
}

// ---------------------------------------------------------------------
// Canonical JSON — the facestate formats' byte form.
// ---------------------------------------------------------------------

/// Serializes a value in the facestate canonical form: object
/// keys sorted, tight separators, strings escaped as the
/// reference implementation's `ensure_ascii` writer escapes
/// them, floats in Python-repr shortest form. Deterministic
/// for every JSON value; this is the byte form every
/// facestate hash is taken over.
pub fn canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_canon_value(value, &mut out);
    out
}

/// The lowercase hex SHA-256 of a value's canonical form —
/// the hash discipline the recipe table's panel binding and
/// the lip-sync manifest are minted under.
pub fn value_sha256(value: &Value) -> String {
    let digest = Sha256::digest(canonical_json(value).as_bytes());
    let mut out = String::with_capacity(64);
    for byte in digest {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

fn write_canon_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Number(number) => {
            if let Some(v) = number.as_i64() {
                out.push_str(&v.to_string());
            } else if let Some(v) = number.as_u64() {
                out.push_str(&v.to_string());
            } else if let Some(v) = number.as_f64() {
                out.push_str(&python_repr_f64(v));
            } else {
                out.push_str("null");
            }
        }
        Value::String(text) => write_canon_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canon_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            // Sort explicitly at write time, as jsonfmt does:
            // serde_json's map order is not a contract when
            // another crate unifies preserve_order on.
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (index, &(key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_canon_string(key, out);
                out.push(':');
                write_canon_value(item, out);
            }
            out.push('}');
        }
    }
}

fn write_canon_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            // Python's ensure_ascii writer escapes everything
            // outside 0x20..=0x7e as \uXXXX, one escape per
            // UTF-16 code unit (surrogate pairs included).
            ch if (ch as u32) < 0x20 || (ch as u32) > 0x7e => {
                let mut buf = [0u16; 2];
                for unit in ch.encode_utf16(&mut buf) {
                    out.push_str(&format!("\\u{unit:04x}"));
                }
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

/// Formats an f64 exactly as Python's `repr` does: the
/// shortest digit string that round-trips, in fixed notation
/// for decimal exponents in `[-4, 16)` and scientific
/// notation outside it, with `.0` appended to integral fixed
/// values and a signed at-least-two-digit exponent in
/// scientific form.
fn python_repr_f64(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value < 0.0 {
            "-inf".to_string()
        } else {
            "inf".to_string()
        };
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    // Rust's exponential formatting emits the same shortest
    // round-trip digit sequence Python's repr computes.
    let scientific = format!("{:e}", value.abs());
    let (mantissa, exponent_text) = scientific
        .split_once('e')
        .expect("exponential format always carries an exponent");
    let exponent: i32 = exponent_text
        .parse()
        .expect("exponential exponent is an integer");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    let mut body = String::new();
    if (-4..16).contains(&exponent) {
        if exponent >= 0 {
            let int_len = (exponent + 1) as usize;
            if digits.len() > int_len {
                body.push_str(&digits[..int_len]);
                body.push('.');
                body.push_str(&digits[int_len..]);
            } else {
                body.push_str(&digits);
                for _ in digits.len()..int_len {
                    body.push('0');
                }
                body.push_str(".0");
            }
        } else {
            body.push_str("0.");
            for _ in 0..(-exponent - 1) {
                body.push('0');
            }
            body.push_str(&digits);
        }
    } else {
        body.push_str(&digits[..1]);
        if digits.len() > 1 {
            body.push('.');
            body.push_str(&digits[1..]);
        }
        body.push('e');
        body.push(if exponent < 0 { '-' } else { '+' });
        let magnitude = exponent.unsigned_abs();
        if magnitude < 10 {
            body.push('0');
        }
        body.push_str(&magnitude.to_string());
    }
    if value < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// Quantises to 6 decimal places, the formats' weight
/// precision: the f64 nearest the correctly rounded
/// 6-decimal value, exactly the reference's `round(x, 6)`.
/// Applied at bake time, at recipe apply time, and at player
/// sample time — nowhere else.
pub fn q6(value: f64) -> f64 {
    format!("{value:.6}")
        .parse()
        .expect("a 6-decimal rendering always parses as f64")
}

/// Rounds to the nearest integer, ties to even — the
/// reference's `round(x)` for frame counts and the player's
/// frame snap.
fn round_half_even(value: f64) -> f64 {
    format!("{value:.0}")
        .parse()
        .expect("an integer rendering always parses as f64")
}

// ---------------------------------------------------------------------
// Panel census (fac-panel-census/1)
// ---------------------------------------------------------------------

/// One morph-target channel on a panel census.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelChannel {
    /// Channel name (a `Fac_` morph target name).
    pub name: String,
    /// Channel kind (`blendshape` on every panel of record).
    pub kind: String,
    /// Minimum weight (0.0 on every panel of record).
    pub min: f64,
    /// Maximum weight (1.0 on every panel of record).
    pub max: f64,
}

/// A panel census: the morph-target panel of one mesh,
/// extracted mechanically from its GLB, hash-bound into
/// every recipe table that targets it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PanelCensus {
    /// Format token: [`PANEL_CENSUS_FORMAT`].
    pub format: String,
    /// The mesh carrying the panel, when the GLB names it.
    #[serde(default)]
    pub mesh: Option<String>,
    /// SHA-256 (lowercase hex) of the source GLB's bytes.
    pub source_glb_sha256: String,
    /// The panel's channels, in GLB target order.
    pub channels: Vec<PanelChannel>,
}

/// Extracts the panel census from GLB bytes: the first mesh
/// carrying a non-empty `extras.targetNames` list supplies
/// the channels, each ranged `[0, 1]`, and the whole input
/// is hashed into `source_glb_sha256`. Bounds-checked
/// before any slicing; refuses a short input, an over-long
/// JSON chunk, a non-string target name, a panel over
/// [`FACESTATE_PANEL_CHANNELS_MAX`], or a GLB with no
/// target-bearing mesh.
pub fn census_from_glb(data: &[u8]) -> FacestateResult<PanelCensus> {
    if data.len() < 20 {
        return Err(malformed("GLB shorter than header + first chunk header"));
    }
    let chunk_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    let chunk_end = 20usize
        .checked_add(chunk_len)
        .filter(|end| *end <= data.len())
        .ok_or_else(|| malformed("GLB JSON chunk overruns the input"))?;
    let gltf: Value = serde_json::from_slice(&data[20..chunk_end])
        .map_err(|error| malformed(format!("GLB JSON chunk does not parse: {error}")))?;
    let meshes = gltf
        .get("meshes")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("GLB carries no meshes array"))?;
    for mesh in meshes {
        let names = mesh
            .get("extras")
            .and_then(|extras| extras.get("targetNames"))
            .and_then(Value::as_array);
        let Some(names) = names.filter(|names| !names.is_empty()) else {
            continue;
        };
        if names.len() > FACESTATE_PANEL_CHANNELS_MAX {
            return Err(malformed(format!(
                "panel carries {} channels, over the bound {FACESTATE_PANEL_CHANNELS_MAX}",
                names.len()
            )));
        }
        let mut channels = Vec::with_capacity(names.len());
        for name in names {
            let Some(name) = name.as_str() else {
                return Err(malformed("GLB targetNames entry is not a string"));
            };
            channels.push(PanelChannel {
                name: name.to_string(),
                kind: "blendshape".to_string(),
                min: 0.0,
                max: 1.0,
            });
        }
        let digest = Sha256::digest(data);
        let mut source_glb_sha256 = String::with_capacity(64);
        for byte in digest {
            source_glb_sha256.push_str(&format!("{byte:02x}"));
        }
        return Ok(PanelCensus {
            format: PANEL_CENSUS_FORMAT.to_string(),
            mesh: mesh.get("name").and_then(Value::as_str).map(str::to_string),
            source_glb_sha256,
            channels,
        });
    }
    Err(malformed("no GLB mesh carries extras.targetNames"))
}

// ---------------------------------------------------------------------
// Recipe table (facestate-recipes/1)
// ---------------------------------------------------------------------

/// The declared apply protocol: reset, pause, apply.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeProtocol {
    /// Step order; the protocol path requires exactly
    /// `["reset", "pause", "apply"]`.
    pub order: Vec<String>,
    /// Reset duration in seconds (declared data).
    pub reset_seconds: f64,
    /// Pause duration in seconds (declared data).
    pub pause_seconds: f64,
}

/// One blink-suppression rule: suppress while the named
/// channel's weight is strictly greater than `gt`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlinkRule {
    /// Panel channel the rule watches.
    pub channel: String,
    /// Strict-greater threshold.
    pub gt: f64,
}

/// The table's blink declaration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BlinkDeclaration {
    /// Blink interval range in seconds, `[min, max]`.
    pub interval_seconds: Vec<f64>,
    /// Blink duration in seconds.
    pub duration_seconds: f64,
    /// Suppression rules, evaluated in order.
    pub suppress_when: Vec<BlinkRule>,
}

/// A named scalar channel beside the blendshape channels,
/// with its value range.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ScalarChannel {
    /// Scalar name.
    pub name: String,
    /// Minimum value.
    pub min: f64,
    /// Maximum value.
    pub max: f64,
}

/// One named expression recipe: blendshape weights plus
/// scalar values. Channels a recipe does not name are 0
/// after the protocol reset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Recipe {
    /// Blendshape weights by channel name, each within the
    /// channel's census range.
    #[serde(default)]
    pub weights: BTreeMap<String, f64>,
    /// Scalar values by scalar name, each within the
    /// scalar's declared range.
    #[serde(default)]
    pub scalars: BTreeMap<String, f64>,
}

/// A `facestate-recipes/1` table: named expression recipes
/// over one panel census, hash-bound to that census, with
/// the apply protocol and blink suppression declared as
/// data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RecipeTable {
    /// Format token: [`RECIPES_FORMAT`].
    pub format: String,
    /// Canonical SHA-256 of the panel census this table
    /// targets; verification refuses any other census.
    pub panel_census_sha256: String,
    /// Fixture character note, when the table is a fixture.
    #[serde(default)]
    pub fixture_character: Option<String>,
    /// The apply protocol declaration.
    pub protocol: RecipeProtocol,
    /// The blink declaration.
    pub blink: BlinkDeclaration,
    /// Scalar channels recipes may set.
    #[serde(default)]
    pub scalar_channels: Vec<ScalarChannel>,
    /// Recipes by name.
    pub recipes: BTreeMap<String, Recipe>,
}

/// Verifies a table against its panel census and returns
/// the list of problems found, in the reference's wording —
/// an empty list is a verified table. Checks the census
/// hash binding, then every recipe's channels and scalars
/// for dangling names and out-of-range values, then the
/// blink rules' channels.
pub fn verify_table(panel: &PanelCensus, table: &RecipeTable) -> Vec<String> {
    let mut problems = Vec::new();
    let panel_value =
        serde_json::to_value(panel).expect("a panel census always serializes to a JSON value");
    if table.panel_census_sha256 != value_sha256(&panel_value) {
        problems.push("panel_census_sha256 mismatch".to_string());
    }
    let known: BTreeMap<&str, &PanelChannel> = panel
        .channels
        .iter()
        .map(|channel| (channel.name.as_str(), channel))
        .collect();
    let scalars: BTreeMap<&str, &ScalarChannel> = table
        .scalar_channels
        .iter()
        .map(|scalar| (scalar.name.as_str(), scalar))
        .collect();
    for (recipe_name, recipe) in &table.recipes {
        for (channel_name, weight) in &recipe.weights {
            match known.get(channel_name.as_str()) {
                None => problems.push(format!(
                    "recipe {recipe_name}: dangling channel {channel_name}"
                )),
                Some(channel) if !(*weight >= channel.min && *weight <= channel.max) => {
                    problems.push(format!(
                        "recipe {recipe_name}: channel {channel_name} weight {} out of range",
                        python_repr_f64(*weight)
                    ));
                }
                Some(_) => {}
            }
        }
        for (scalar_name, value) in &recipe.scalars {
            match scalars.get(scalar_name.as_str()) {
                None => problems.push(format!(
                    "recipe {recipe_name}: dangling scalar channel {scalar_name}"
                )),
                Some(scalar) if !(*value >= scalar.min && *value <= scalar.max) => {
                    problems.push(format!(
                        "recipe {recipe_name}: scalar {scalar_name} weight {} out of range",
                        python_repr_f64(*value)
                    ));
                }
                Some(_) => {}
            }
        }
    }
    for rule in &table.blink.suppress_when {
        if !known.contains_key(rule.channel.as_str()) {
            problems.push(format!("blink rule: dangling channel {}", rule.channel));
        }
    }
    problems
}

/// Refuses a table [`verify_table`] reports any problem
/// for, with every problem named in the refusal.
pub fn require_valid(panel: &PanelCensus, table: &RecipeTable) -> FacestateResult<()> {
    let problems = verify_table(panel, table);
    if problems.is_empty() {
        Ok(())
    } else {
        Err(refused(problems.join("; ")))
    }
}

/// Whether a blink is suppressed in `state` under the
/// table's declared rules: any rule whose channel weight
/// is strictly greater than its threshold suppresses.
pub fn blink_suppressed(state: &BTreeMap<String, f64>, table: &RecipeTable) -> bool {
    table
        .blink
        .suppress_when
        .iter()
        .any(|rule| state.get(&rule.channel).copied().unwrap_or(0.0) > rule.gt)
}

/// Applies one recipe and returns the new channel state
/// (blendshape channels only; scalars are authored data,
/// not runtime state).
///
/// The protocol path (`use_protocol = true`) first resets
/// every panel channel to 0, then applies the recipe's
/// weights quantised by [`q6`] — no residue from a previous
/// recipe survives. The direct path overwrites only the
/// named channels of `state`, so residue persists; it
/// exists as the gate control that proves the protocol
/// matters. Refuses an unknown recipe name, and on the
/// protocol path a protocol order other than
/// `[reset, pause, apply]`.
pub fn apply_recipe(
    state: &BTreeMap<String, f64>,
    panel: &PanelCensus,
    table: &RecipeTable,
    name: &str,
    use_protocol: bool,
) -> FacestateResult<BTreeMap<String, f64>> {
    let Some(recipe) = table.recipes.get(name) else {
        return Err(refused(format!("unknown recipe {name}")));
    };
    let mut new_state = if use_protocol {
        if table.protocol.order != ["reset", "pause", "apply"] {
            return Err(refused(format!(
                "protocol order must be [reset, pause, apply], got {:?}",
                table.protocol.order
            )));
        }
        panel
            .channels
            .iter()
            .map(|channel| (channel.name.clone(), 0.0))
            .collect()
    } else {
        state.clone()
    };
    for (channel, weight) in &recipe.weights {
        new_state.insert(channel.clone(), q6(*weight));
    }
    Ok(new_state)
}

// ---------------------------------------------------------------------
// Baked per-line lip-sync (facestate-lipsync/1)
// ---------------------------------------------------------------------

/// One viseme anchor on a line sequence.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct VisemeAnchor {
    /// Anchor time in seconds from the line's start.
    pub t: f64,
    /// Viseme name (see the module's viseme map).
    pub viseme: String,
}

/// A line sequence: the authored input to the baker — one
/// voice line's text and its stated viseme anchors.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LineSequence {
    /// Line identifier the baked asset is indexed by.
    pub line_id: String,
    /// The line's text.
    pub text: String,
    /// Bake rate in hertz (integral; see the module docs'
    /// declared port decisions).
    pub rate_hz: u32,
    /// Line duration in seconds.
    pub duration_s: f64,
    /// Viseme anchors, in any order (the baker sorts them).
    pub visemes: Vec<VisemeAnchor>,
}

/// One baked key: weights at one frame time.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LipsyncKey {
    /// Frame time in seconds, quantised by [`q6`].
    pub t: f64,
    /// Channel weights at this frame (every channel in the
    /// asset's channel set, named or 0).
    pub weights: BTreeMap<String, f64>,
}

/// A baked lip-sync asset body.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LipsyncAsset {
    /// Format token: [`LIPSYNC_FORMAT`].
    pub format: String,
    /// Line identifier.
    pub line_id: String,
    /// The line's text.
    pub text: String,
    /// Bake rate in hertz.
    pub rate_hz: u32,
    /// The asset's channel set, sorted.
    pub channels: Vec<String>,
    /// Baked keys, one per frame.
    pub keys: Vec<LipsyncKey>,
}

/// The bake manifest: provenance and integrity for one
/// baked asset. `asset_sha256` is the canonical SHA-256 of
/// the asset body; the player refuses any asset whose hash
/// does not reproduce.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LipsyncManifest {
    /// Canonical SHA-256 of the source line sequence.
    pub source_sequence_sha256: String,
    /// The asset's channel set, sorted.
    pub channel_set: Vec<String>,
    /// Bake rate in hertz.
    pub rate_hz: u32,
    /// Baked frame count.
    pub frames: u32,
    /// Canonical SHA-256 of the asset body.
    pub asset_sha256: String,
}

/// A baked line: manifest plus asset, the unit the player
/// loads.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BakedLine {
    /// The bake manifest.
    pub manifest: LipsyncManifest,
    /// The baked asset.
    pub asset: LipsyncAsset,
}

/// The estate-authored viseme map: viseme name to its
/// `Fac_` mouth-channel weights. `rest` and `mbp` are
/// empty — bilabial closure is all mouth channels at 0;
/// the 36-key panel of record has no dedicated close key
/// (it exists only on the cured 49-key panel).
const VISEME_MAP: &[(&str, &[(&str, f64)])] = &[
    ("rest", &[]),
    ("aa", &[("Fac_Mth_Aa", 1.0), ("Fac_Mth_Open", 0.55)]),
    ("ii", &[("Fac_Mth_Ii", 1.0), ("Fac_Mth_Smile", 0.25)]),
    ("uu", &[("Fac_Mth_Uu", 1.0), ("Fac_Mth_Open", 0.20)]),
    ("ee", &[("Fac_Mth_Ee", 1.0)]),
    ("oo", &[("Fac_Mth_Oo", 1.0), ("Fac_Mth_Open", 0.30)]),
    ("mbp", &[]),
    ("talk", &[("Fac_Mth_Talk", 1.0), ("Fac_Mth_Open", 0.35)]),
];

fn viseme_weights(viseme: &str) -> Option<&'static [(&'static str, f64)]> {
    VISEME_MAP
        .iter()
        .find(|(name, _)| *name == viseme)
        .map(|(_, weights)| *weights)
}

/// Bakes one line sequence into a [`BakedLine`]: anchors
/// are linearly interpolated, sampled at `rate_hz` over
/// `duration_s`, weights quantised by [`q6`], and the
/// manifest minted over canonical hashes. Deterministic —
/// the same sequence always bakes to the same bytes.
/// Refuses an unknown viseme by name, a viseme-map channel
/// the panel does not carry by name, non-finite times, or
/// a frame count over [`FACESTATE_KEYS_PER_LINE_MAX`].
pub fn bake_line(panel: &PanelCensus, seq: &LineSequence) -> FacestateResult<BakedLine> {
    if seq.visemes.len() > FACESTATE_ANCHORS_PER_LINE_MAX {
        return Err(malformed(format!(
            "line carries {} viseme anchors, over the bound {FACESTATE_ANCHORS_PER_LINE_MAX}",
            seq.visemes.len()
        )));
    }
    if seq.visemes.is_empty() {
        return Err(malformed("line sequence carries no viseme anchors"));
    }
    if !seq.duration_s.is_finite() || seq.duration_s < 0.0 {
        return Err(malformed(
            "line duration is not a finite non-negative number",
        ));
    }
    let mut required_channels: BTreeSet<&str> = BTreeSet::new();
    for anchor in &seq.visemes {
        if !anchor.t.is_finite() {
            return Err(malformed("viseme anchor time is not finite"));
        }
        let Some(weights) = viseme_weights(&anchor.viseme) else {
            return Err(refused(format!("unknown viseme {}", anchor.viseme)));
        };
        required_channels.extend(weights.iter().map(|(name, _)| *name));
    }
    let panel_channels: BTreeSet<&str> = panel
        .channels
        .iter()
        .map(|channel| channel.name.as_str())
        .collect();
    for channel in &required_channels {
        if !panel_channels.contains(channel) {
            return Err(refused(format!("viseme map: dangling channel {channel}")));
        }
    }
    let rate = f64::from(seq.rate_hz);
    let frames_f = round_half_even(seq.duration_s * rate) + 1.0;
    if frames_f > FACESTATE_KEYS_PER_LINE_MAX as f64 {
        return Err(malformed(format!(
            "line bakes to {frames_f} frames, over the bound {FACESTATE_KEYS_PER_LINE_MAX}"
        )));
    }
    let frames = frames_f as u32;
    let mut anchors: Vec<&VisemeAnchor> = seq.visemes.iter().collect();
    anchors.sort_by(|a, b| a.t.partial_cmp(&b.t).unwrap_or(std::cmp::Ordering::Equal));
    let mut keys = Vec::with_capacity(frames as usize);
    for frame in 0..frames {
        let t = f64::from(frame) / rate;
        let weights = interp_anchors(&anchors, t);
        keys.push(LipsyncKey {
            t: q6(t),
            weights: required_channels
                .iter()
                .map(|channel| {
                    (
                        (*channel).to_string(),
                        q6(weights.get(*channel).copied().unwrap_or(0.0)),
                    )
                })
                .collect(),
        });
    }
    let channels: Vec<String> = required_channels
        .iter()
        .map(|channel| (*channel).to_string())
        .collect();
    let asset = LipsyncAsset {
        format: LIPSYNC_FORMAT.to_string(),
        line_id: seq.line_id.clone(),
        text: seq.text.clone(),
        rate_hz: seq.rate_hz,
        channels: channels.clone(),
        keys,
    };
    let seq_value =
        serde_json::to_value(seq).expect("a line sequence always serializes to a JSON value");
    let asset_value =
        serde_json::to_value(&asset).expect("a lip-sync asset always serializes to a JSON value");
    let manifest = LipsyncManifest {
        source_sequence_sha256: value_sha256(&seq_value),
        channel_set: channels,
        rate_hz: seq.rate_hz,
        frames,
        asset_sha256: value_sha256(&asset_value),
    };
    Ok(BakedLine { manifest, asset })
}

/// Looks up one channel's weight in a viseme map entry
/// (0.0 when the viseme does not name the channel).
fn map_weight(weights: &[(&str, f64)], channel: &str) -> f64 {
    weights
        .iter()
        .find(|(name, _)| *name == channel)
        .map_or(0.0, |(_, weight)| *weight)
}

/// Interpolates the viseme anchors at time `t`: the first
/// anchor's weights before it, the last anchor's after it,
/// a linear blend across the containing span between.
fn interp_anchors(anchors: &[&VisemeAnchor], t: f64) -> BTreeMap<String, f64> {
    let first = anchors[0];
    let last = anchors[anchors.len() - 1];
    if t <= first.t {
        return viseme_weights(&first.viseme)
            .expect("anchors are viseme-validated before interpolation")
            .iter()
            .map(|(name, weight)| ((*name).to_string(), *weight))
            .collect();
    }
    if t >= last.t {
        return viseme_weights(&last.viseme)
            .expect("anchors are viseme-validated before interpolation")
            .iter()
            .map(|(name, weight)| ((*name).to_string(), *weight))
            .collect();
    }
    for pair in anchors.windows(2) {
        let (a, b) = (pair[0], pair[1]);
        if a.t <= t && t <= b.t {
            let span = b.t - a.t;
            let k = if span == 0.0 { 0.0 } else { (t - a.t) / span };
            let weights_a = viseme_weights(&a.viseme)
                .expect("anchors are viseme-validated before interpolation");
            let weights_b = viseme_weights(&b.viseme)
                .expect("anchors are viseme-validated before interpolation");
            let mut names: BTreeSet<&str> = BTreeSet::new();
            names.extend(weights_a.iter().map(|(name, _)| *name));
            names.extend(weights_b.iter().map(|(name, _)| *name));
            let mut out = BTreeMap::new();
            for name in names {
                let value =
                    map_weight(weights_a, name) * (1.0 - k) + map_weight(weights_b, name) * k;
                out.insert(name.to_string(), value);
            }
            return out;
        }
    }
    unreachable!("a time inside the anchor range always falls in a span")
}

/// Loads a baked line for playback: verifies the asset's
/// canonical hash against the manifest and refuses a
/// mismatch by that check. The player takes only the
/// asset and manifest — no baker state.
pub fn player_load(baked: &BakedLine) -> FacestateResult<()> {
    let asset_value = serde_json::to_value(&baked.asset)
        .expect("a lip-sync asset always serializes to a JSON value");
    if value_sha256(&asset_value) != baked.manifest.asset_sha256 {
        return Err(refused(
            "asset hash mismatch: refused (manifest asset_sha256)",
        ));
    }
    Ok(())
}

/// Samples a baked line at time `t` (seconds), returning
/// every channel in the asset's channel set. Deterministic:
/// the position snaps to a frame within 1e-4 of one, and
/// between frames the sample is the linear blend of the
/// neighbouring keys, quantised by [`q6`]. Refuses a
/// negative or non-finite `t` (see the module docs'
/// declared port decisions) and an asset with no keys.
pub fn player_sample(baked: &BakedLine, t: f64) -> FacestateResult<BTreeMap<String, f64>> {
    if !t.is_finite() || t < 0.0 {
        return Err(refused(format!(
            "sample time {} is not a finite non-negative number",
            python_repr_f64(t)
        )));
    }
    let asset = &baked.asset;
    if asset.keys.is_empty() {
        return Err(refused("asset carries no keys"));
    }
    let rate = f64::from(asset.rate_hz);
    let mut pos = t * rate;
    if (pos - round_half_even(pos)).abs() < 1e-4 {
        pos = round_half_even(pos);
    }
    let index = pos as usize;
    if index >= asset.keys.len() - 1 {
        return Ok(asset.keys[asset.keys.len() - 1].weights.clone());
    }
    let frac = pos - index as f64;
    let (a, b) = (&asset.keys[index].weights, &asset.keys[index + 1].weights);
    Ok(asset
        .channels
        .iter()
        .map(|channel| {
            let value = a.get(channel).copied().unwrap_or(0.0) * (1.0 - frac)
                + b.get(channel).copied().unwrap_or(0.0) * frac;
            (channel.clone(), q6(value))
        })
        .collect())
}

// ---------------------------------------------------------------------
// Bounded parsing
// ---------------------------------------------------------------------

fn parse_document<T: serde::de::DeserializeOwned>(text: &str, what: &str) -> FacestateResult<T> {
    if text.len() > FACESTATE_BYTES_MAX {
        return Err(malformed(format!(
            "{what} is {} bytes, over the bound {FACESTATE_BYTES_MAX}",
            text.len()
        )));
    }
    serde_json::from_str(text).map_err(|error| malformed(format!("{what} does not parse: {error}")))
}

fn require_format(actual: &str, expected: &str, what: &str) -> FacestateResult<()> {
    if actual == expected {
        Ok(())
    } else {
        Err(malformed(format!(
            "{what} declares format {actual}, not {expected}"
        )))
    }
}

/// Parses a panel census document, bounded by
/// [`FACESTATE_BYTES_MAX`] and [`FACESTATE_PANEL_CHANNELS_MAX`],
/// with its format token checked.
pub fn parse_panel_census(text: &str) -> FacestateResult<PanelCensus> {
    let panel: PanelCensus = parse_document(text, "panel census")?;
    require_format(&panel.format, PANEL_CENSUS_FORMAT, "panel census")?;
    if panel.channels.len() > FACESTATE_PANEL_CHANNELS_MAX {
        return Err(malformed(format!(
            "panel carries {} channels, over the bound {FACESTATE_PANEL_CHANNELS_MAX}",
            panel.channels.len()
        )));
    }
    Ok(panel)
}

/// Parses a recipe table document, bounded by
/// [`FACESTATE_BYTES_MAX`] and [`FACESTATE_RECIPES_MAX`],
/// with its format token checked. Parsing is not
/// verification — run [`verify_table`] against the census.
pub fn parse_recipe_table(text: &str) -> FacestateResult<RecipeTable> {
    let table: RecipeTable = parse_document(text, "recipe table")?;
    require_format(&table.format, RECIPES_FORMAT, "recipe table")?;
    if table.recipes.len() > FACESTATE_RECIPES_MAX {
        return Err(malformed(format!(
            "table carries {} recipes, over the bound {FACESTATE_RECIPES_MAX}",
            table.recipes.len()
        )));
    }
    Ok(table)
}

/// Parses a line sequence document, bounded by
/// [`FACESTATE_BYTES_MAX`] and
/// [`FACESTATE_ANCHORS_PER_LINE_MAX`].
pub fn parse_line_sequence(text: &str) -> FacestateResult<LineSequence> {
    let seq: LineSequence = parse_document(text, "line sequence")?;
    if seq.visemes.len() > FACESTATE_ANCHORS_PER_LINE_MAX {
        return Err(malformed(format!(
            "line carries {} viseme anchors, over the bound {FACESTATE_ANCHORS_PER_LINE_MAX}",
            seq.visemes.len()
        )));
    }
    Ok(seq)
}

/// Parses a baked line document, bounded by
/// [`FACESTATE_BYTES_MAX`], [`FACESTATE_KEYS_PER_LINE_MAX`],
/// and [`FACESTATE_LINE_CHANNELS_MAX`], with the asset's
/// format token checked. Parsing is not loading — run
/// [`player_load`] before sampling.
pub fn parse_baked_line(text: &str) -> FacestateResult<BakedLine> {
    let baked: BakedLine = parse_document(text, "baked line")?;
    require_format(&baked.asset.format, LIPSYNC_FORMAT, "baked line asset")?;
    if baked.asset.keys.len() > FACESTATE_KEYS_PER_LINE_MAX {
        return Err(malformed(format!(
            "asset carries {} keys, over the bound {FACESTATE_KEYS_PER_LINE_MAX}",
            baked.asset.keys.len()
        )));
    }
    if baked.asset.channels.len() > FACESTATE_LINE_CHANNELS_MAX {
        return Err(malformed(format!(
            "asset carries {} channels, over the bound {FACESTATE_LINE_CHANNELS_MAX}",
            baked.asset.channels.len()
        )));
    }
    Ok(baked)
}

#[cfg(test)]
mod tests {
    use super::{canonical_json, python_repr_f64, q6, round_half_even};
    use serde_json::json;

    #[test]
    fn repr_matches_python_on_the_fixture_forms() {
        // Every pair is Python's own repr of the value.
        assert_eq!(python_repr_f64(0.1), "0.1");
        assert_eq!(python_repr_f64(1.0), "1.0");
        assert_eq!(python_repr_f64(2.0), "2.0");
        assert_eq!(python_repr_f64(0.55), "0.55");
        assert_eq!(python_repr_f64(1.6), "1.6");
        assert_eq!(python_repr_f64(0.077778), "0.077778");
        assert_eq!(python_repr_f64(0.0001), "0.0001");
        assert_eq!(python_repr_f64(1e-5), "1e-05");
        assert_eq!(python_repr_f64(1e16), "1e+16");
        assert_eq!(python_repr_f64(1.5e16), "1.5e+16");
        assert_eq!(python_repr_f64(100.0), "100.0");
        assert_eq!(python_repr_f64(-0.0), "-0.0");
        assert_eq!(python_repr_f64(-2.5), "-2.5");
        assert_eq!(
            python_repr_f64(123_456_789.123_456_79),
            "123456789.12345679"
        );
    }

    #[test]
    fn canon_sorts_keys_compacts_and_escapes_like_the_reference() {
        let doc = json!({"b": 1, "a": "Come on \u{2014} dawn", "c": [30, 1.0, 0.1]});
        assert_eq!(
            canonical_json(&doc),
            "{\"a\":\"Come on \\u2014 dawn\",\"b\":1,\"c\":[30,1.0,0.1]}"
        );
    }

    #[test]
    fn q6_rounds_half_even_at_the_sixth_decimal() {
        assert_eq!(q6(0.222_222_222_2), 0.222_222);
        assert_eq!(q6(0.077_777_777_7), 0.077_778);
        assert_eq!(q6(1.0), 1.0);
        assert_eq!(q6(0.000_000_4), 0.0);
        assert!(q6(-0.000_000_4) == 0.0 && q6(-0.000_000_4).is_sign_negative());
    }

    #[test]
    fn round_half_even_matches_python_round() {
        assert_eq!(round_half_even(48.000_000_000_01), 48.0);
        assert_eq!(round_half_even(2.5), 2.0);
        assert_eq!(round_half_even(3.5), 4.0);
        assert_eq!(round_half_even(0.5), 0.0);
    }
}
