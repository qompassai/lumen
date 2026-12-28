//! The `[EMOTION:…]` tag protocol and its frozen persona
//! spec, `persona-emotion/1` — the Persona Engine take of
//! VTuber grill item 5 (§B of the spec of record), built into
//! lumen's expression surface. This tree's own implementation;
//! no code is shared with the other trees' legs.
//!
//! Source of record: `elevenyellow/handcrafted-persona-engine`
//! @ a709b18b (`EmotionProcessor` extraction and timing
//! resolution, `EmotionAnimationService` application). Licence
//! evidence: no LICENSE or NOTICE file exists anywhere in that
//! tree (full-tree search, 2026-12-28); the Owner's standing
//! no-licence standard treats no recorded licence as
//! unrestricted use, and this take is made under that standard.
//!
//! The protocol, end to end:
//!
//! - **Extraction** ([`extract_tags`]): every `[EMOTION:<tag>]`
//!   in LLM output text is stripped, and each tag's character
//!   offset **in the cleaned text** is recorded. An empty tag
//!   value is skipped with a warning and not recorded — and,
//!   as in the source, it is not stripped either: the source's
//!   extraction loop continues before the removal step, so the
//!   empty tag stays in the cleaned text. Offsets count
//!   Unicode scalar values (Rust `char`s); the source counts
//!   UTF-16 code units — the one named deviation, invisible on
//!   the Basic Multilingual Plane's non-surrogate text.
//! - **Timing resolution** ([`resolve_segment`]): given a
//!   segment's per-token (text, whitespace, start_ts), a tag
//!   fires at the start_ts of the token whose span first covers
//!   its offset. Offsets are consumed in order with a running
//!   cursor carried across segments, exactly as the source's
//!   post-processor carries its metadata cursor.
//! - **Application** ([`EmotionState`]): on fire, the mapped
//!   expression + motion group is set at force priority; the
//!   expression holds [`PersonaSpec::hold_seconds`] (3.0 s in
//!   the spec of record), then reverts to the neutral
//!   expression / talking motion group at normal priority,
//!   unless a newer tag overrode it first.
//!
//! The **frozen spec** is a data file: JSON with the format id
//! `persona-emotion/1`, the closed tag table (tag, expression,
//! motion_group), `hold_seconds`, and the neutral
//! expression/group. Its identity is the SHA-256 over its
//! canonical bytes ([`PersonaSpec::canonical_bytes`]),
//! carried wherever the spec is referenced
//! ([`PersonaSpec::id`]). Persona *data* — which character
//! uses which expressions — stays eigenstyle's; this module
//! is protocol + mapper only.
//!
//! The tag set is **closed**: the 17 tags of the spec of
//! record. A spec file carrying a tag outside the closed set,
//! a duplicate tag, or a malformed body (bad JSON, missing
//! fields, hold ≤ 0) is refused by name at load
//! ([`PersonaSpec::load`]). Runtime text carrying an unknown
//! tag is a named error from the mapper
//! ([`PersonaSpec::lookup`]), never a panic and never a
//! silently invented mapping.

use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::Live2dError;

/// The frozen persona spec format this module loads.
pub const PERSONA_EMOTION_FORMAT: &str = "persona-emotion/1";

/// The spec of record, generated from `ITEM5-SPEC.json` (the
/// grill intake's machine extraction of the source's emotion
/// map) — the 17-tag closed set, hold 3.0 s, neutral
/// expression `neutral`, neutral motion group `Talking`.
pub const PERSONA_EMOTION_JSON: &str = include_str!("../data/persona-emotion-1.json");

/// The closed tag set: the 17 tags a persona spec may carry.
/// A spec tag outside this set is refused at load.
pub const CLOSED_TAGS: [&str; 17] = [
    "😊", "🤩", "😎", "😏", "💪", "😳", "😲", "🤔", "👀", "😤", "😢", "😅", "🙄", "💕", "😂", "🔥",
    "✨",
];

/// One row of the spec's tag table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TagMapping {
    /// The tag as it appears inside `[EMOTION:…]`.
    pub tag: String,
    /// The expression id the tag sets.
    pub expression: String,
    /// The motion group the tag sets.
    pub motion_group: String,
}

/// A loaded, validated `persona-emotion/1` spec.
#[derive(Debug, Clone, PartialEq)]
pub struct PersonaSpec {
    tags: Vec<TagMapping>,
    hold_seconds: f64,
    neutral_expression: String,
    neutral_motion_group: String,
    canonical: String,
}

fn refusal(code: &'static str, message: impl Into<String>) -> Live2dError {
    Live2dError::new(code, message)
}

impl PersonaSpec {
    /// Load and validate a spec from its JSON text. Every
    /// defect is a named refusal: bad JSON, a wrong or missing
    /// format id, missing fields, an empty tag table, a tag
    /// outside the closed set, a duplicate tag, an empty
    /// expression or motion group, or a hold that is not a
    /// positive finite number.
    pub fn load(json: &str) -> Result<PersonaSpec, Live2dError> {
        let value: Value = serde_json::from_str(json).map_err(|e| {
            refusal(
                "persona-emotion/malformed",
                format!("persona-emotion spec is not valid JSON: {e}"),
            )
        })?;
        let obj = value.as_object().ok_or_else(|| {
            refusal(
                "persona-emotion/malformed",
                "persona-emotion spec is not a JSON object",
            )
        })?;
        let format = obj.get("format").and_then(Value::as_str).ok_or_else(|| {
            refusal(
                "persona-emotion/malformed",
                "persona-emotion spec has no string `format`",
            )
        })?;
        if format != PERSONA_EMOTION_FORMAT {
            return Err(refusal(
                "persona-emotion/unsupported-format",
                format!("persona-emotion format: expected {PERSONA_EMOTION_FORMAT}, got {format}"),
            ));
        }
        let hold_seconds = obj
            .get("hold_seconds")
            .and_then(Value::as_f64)
            .ok_or_else(|| {
                refusal(
                    "persona-emotion/malformed",
                    "persona-emotion spec has no numeric `hold_seconds`",
                )
            })?;
        if !hold_seconds.is_finite() || hold_seconds <= 0.0 {
            return Err(refusal(
                "persona-emotion/bad-hold",
                format!(
                    "persona-emotion hold_seconds must be positive and finite, got {hold_seconds}"
                ),
            ));
        }
        let neutral = obj
            .get("neutral")
            .and_then(Value::as_object)
            .ok_or_else(|| {
                refusal(
                    "persona-emotion/malformed",
                    "persona-emotion spec has no `neutral` object",
                )
            })?;
        let neutral_expression = neutral
            .get("expression")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                refusal(
                    "persona-emotion/malformed",
                    "persona-emotion neutral expression is missing or empty",
                )
            })?
            .to_string();
        let neutral_motion_group = neutral
            .get("motion_group")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .ok_or_else(|| {
                refusal(
                    "persona-emotion/malformed",
                    "persona-emotion neutral motion_group is missing or empty",
                )
            })?
            .to_string();
        let rows = obj
            .get("tags")
            .and_then(Value::as_array)
            .filter(|rows| !rows.is_empty())
            .ok_or_else(|| {
                refusal(
                    "persona-emotion/malformed",
                    "persona-emotion spec has no non-empty `tags` array",
                )
            })?;
        let mut tags: Vec<TagMapping> = Vec::with_capacity(rows.len());
        for row in rows {
            let row = row.as_object().ok_or_else(|| {
                refusal(
                    "persona-emotion/malformed",
                    "persona-emotion tag row is not an object",
                )
            })?;
            let field = |name: &str| -> Result<String, Live2dError> {
                row.get(name)
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(str::to_string)
                    .ok_or_else(|| {
                        refusal(
                            "persona-emotion/malformed",
                            format!("persona-emotion tag row has no non-empty `{name}`"),
                        )
                    })
            };
            let mapping = TagMapping {
                tag: field("tag")?,
                expression: field("expression")?,
                motion_group: field("motion_group")?,
            };
            if !CLOSED_TAGS.contains(&mapping.tag.as_str()) {
                return Err(refusal(
                    "persona-emotion/tag-not-in-closed-set",
                    format!(
                        "persona-emotion tag {:?} is not in the closed set of {} tags",
                        mapping.tag,
                        CLOSED_TAGS.len()
                    ),
                ));
            }
            if tags.iter().any(|t| t.tag == mapping.tag) {
                return Err(refusal(
                    "persona-emotion/duplicate-tag",
                    format!("persona-emotion tag {:?} appears twice", mapping.tag),
                ));
            }
            tags.push(mapping);
        }
        // Canonical form: rows sorted by tag, fixed field
        // order, compact separators. The spec's identity is
        // the SHA-256 over these bytes, so two texts that load
        // to the same spec share one identity.
        let mut sorted = tags.clone();
        sorted.sort_by(|a, b| a.tag.cmp(&b.tag));
        let mut canonical = String::new();
        canonical.push_str("{\"format\":\"persona-emotion/1\",\"hold_seconds\":");
        canonical.push_str(&format!("{hold_seconds}"));
        canonical.push_str(",\"neutral\":{\"expression\":");
        canonical.push_str(&json_string(&neutral_expression));
        canonical.push_str(",\"motion_group\":");
        canonical.push_str(&json_string(&neutral_motion_group));
        canonical.push_str("},\"tags\":[");
        for (i, t) in sorted.iter().enumerate() {
            if i > 0 {
                canonical.push(',');
            }
            canonical.push_str("{\"tag\":");
            canonical.push_str(&json_string(&t.tag));
            canonical.push_str(",\"expression\":");
            canonical.push_str(&json_string(&t.expression));
            canonical.push_str(",\"motion_group\":");
            canonical.push_str(&json_string(&t.motion_group));
            canonical.push('}');
        }
        canonical.push_str("]}");
        Ok(PersonaSpec {
            tags,
            hold_seconds,
            neutral_expression,
            neutral_motion_group,
            canonical,
        })
    }

    /// The spec of record (the intake's extracted emotion map).
    pub fn of_record() -> PersonaSpec {
        // The embedded spec is generated from the JSON of
        // record and gated by this module's tests; a failure
        // here is a build defect, not a runtime condition.
        PersonaSpec::load(PERSONA_EMOTION_JSON).expect("embedded persona-emotion/1 spec loads")
    }

    /// The canonical bytes whose SHA-256 is the spec's identity.
    pub fn canonical_bytes(&self) -> &[u8] {
        self.canonical.as_bytes()
    }

    /// The spec's identity: SHA-256 over its canonical bytes,
    /// lower-case hex.
    pub fn id(&self) -> String {
        let digest = Sha256::digest(self.canonical.as_bytes());
        let mut out = String::with_capacity(64);
        for byte in digest {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }

    /// How long a fired expression holds before reverting to
    /// neutral, in seconds (3.0 in the spec of record).
    pub fn hold_seconds(&self) -> f64 {
        self.hold_seconds
    }

    /// The neutral expression id (`neutral`).
    pub fn neutral_expression(&self) -> &str {
        &self.neutral_expression
    }

    /// The neutral motion group (`Talking`).
    pub fn neutral_motion_group(&self) -> &str {
        &self.neutral_motion_group
    }

    /// The tag table, in spec order.
    pub fn tags(&self) -> &[TagMapping] {
        &self.tags
    }

    /// Map a runtime tag to its expression + motion group. A
    /// tag the spec does not carry is a named error, never a
    /// panic and never an invented mapping.
    pub fn lookup(&self, tag: &str) -> Result<&TagMapping, Live2dError> {
        self.tags.iter().find(|t| t.tag == tag).ok_or_else(|| {
            refusal(
                "persona-emotion/unknown-tag",
                format!("persona-emotion tag {tag:?} is not in the spec's tag table"),
            )
        })
    }
}

/// Minimal JSON string quoting for the canonical form:
/// the strings a spec carries are ids and emoji tags, so
/// only the quote, the backslash and control characters
/// need escaping.
fn json_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// One extracted tag: its value and its character offset in
/// the cleaned text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EmotionMarker {
    /// Character offset in the cleaned text (Unicode scalars).
    pub offset: usize,
    /// The tag value from inside `[EMOTION:…]`.
    pub tag: String,
}

/// The result of [`extract_tags`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Extraction {
    /// The text with every recorded tag stripped.
    pub clean_text: String,
    /// The recorded tags, in text order.
    pub markers: Vec<EmotionMarker>,
    /// Warnings for skipped tags (empty values), in text order.
    pub warnings: Vec<String>,
}

/// Strip every `[EMOTION:…]` tag from `text`, recording each
/// tag's character offset in the cleaned text. An empty tag
/// value is skipped with a warning, is not recorded, and —
/// following the source exactly — is left in the cleaned
/// text. An unterminated `[EMOTION:` is not a tag and stays.
pub fn extract_tags(text: &str) -> Extraction {
    let chars: Vec<char> = text.chars().collect();
    let open: Vec<char> = "[EMOTION:".chars().collect();
    let mut clean: Vec<char> = Vec::with_capacity(chars.len());
    let mut markers = Vec::new();
    let mut warnings = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i..].starts_with(&open)
            && let Some(rel_close) = chars[i + open.len()..].iter().position(|&c| c == ']')
        {
            let close = i + open.len() + rel_close;
            let value: String = chars[i + open.len()..close].iter().collect();
            if value.trim().is_empty() {
                warnings.push(format!(
                    "empty emotion tag at index {} skipped",
                    clean.len()
                ));
                // Source semantics: the empty tag is not
                // stripped; copy it through verbatim.
                clean.extend_from_slice(&chars[i..=close]);
            } else {
                markers.push(EmotionMarker {
                    offset: clean.len(),
                    tag: value,
                });
            }
            i = close + 1;
            continue;
        }
        clean.push(chars[i]);
        i += 1;
    }
    Extraction {
        clean_text: clean.into_iter().collect(),
        markers,
        warnings,
    }
}

/// One token's timing within a segment: its text, the
/// whitespace that follows it, and its start timestamp.
#[derive(Debug, Clone, PartialEq)]
pub struct TokenTiming {
    pub text: String,
    pub whitespace: String,
    /// Start timestamp, seconds.
    pub start_ts: f64,
}

/// One resolved emotion event: a tag firing at a timestamp.
#[derive(Debug, Clone, PartialEq)]
pub struct TimedEmotion {
    /// The timestamp the tag fires at, seconds.
    pub t_s: f64,
    /// The tag value.
    pub tag: String,
}

/// Resolve one segment's share of `markers` against its
/// token timings. `cursor` is the running character cursor
/// carried across segments (0 for the first); the returned
/// cursor is where the next segment continues. A marker
/// fires at the start_ts of the token whose span — counted
/// from the cursor, token text plus following whitespace —
/// first covers its offset. Markers already behind the
/// cursor are skipped, in order, as the source skips them.
pub fn resolve_segment(
    markers: &[EmotionMarker],
    tokens: &[TokenTiming],
    cursor: usize,
) -> (Vec<TimedEmotion>, usize) {
    let mut idx = 0;
    while idx < markers.len() && markers[idx].offset < cursor {
        idx += 1;
    }
    let mut timed = Vec::new();
    let mut char_cursor = cursor;
    for token in tokens {
        let token_end = char_cursor + token.text.chars().count() + token.whitespace.chars().count();
        while idx < markers.len() && markers[idx].offset < token_end {
            timed.push(TimedEmotion {
                t_s: token.start_ts,
                tag: markers[idx].tag.clone(),
            });
            idx += 1;
        }
        char_cursor = token_end;
    }
    (timed, char_cursor)
}

/// Motion priority of an applied state: emotion motions take
/// force priority; the neutral talking motion is normal.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MotionPriority {
    /// An emotion motion: overrides the talking motion.
    Force,
    /// The neutral talking motion.
    Normal,
}

/// The applied (expression, motion group, priority) at a
/// moment in time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppliedEmotion {
    pub expression: String,
    pub motion_group: String,
    pub priority: MotionPriority,
}

/// The application state machine: which expression and motion
/// group are live at a given time. Firing a tag sets its
/// mapped pair at force priority; after the spec's hold the
/// state reverts to the neutral pair at normal priority,
/// unless a newer tag fired in between.
#[derive(Debug, Clone, PartialEq)]
pub struct EmotionState {
    spec: PersonaSpec,
    active: Option<(TagMapping, f64)>,
}

impl EmotionState {
    /// A fresh state (neutral) over `spec`.
    pub fn new(spec: PersonaSpec) -> EmotionState {
        EmotionState { spec, active: None }
    }

    /// Fire a tag at time `t_s`. An unknown tag is the
    /// mapper's named error; the state is unchanged.
    pub fn fire(&mut self, tag: &str, t_s: f64) -> Result<AppliedEmotion, Live2dError> {
        let mapping = self.spec.lookup(tag)?.clone();
        self.active = Some((mapping, t_s));
        Ok(self.at(t_s))
    }

    /// The applied pair at time `t_s`: the fired tag's pair
    /// while its hold lasts, neutral after.
    pub fn at(&self, t_s: f64) -> AppliedEmotion {
        if let Some((mapping, fired_at)) = &self.active
            && t_s >= *fired_at
            && t_s < *fired_at + self.spec.hold_seconds
        {
            return AppliedEmotion {
                expression: mapping.expression.clone(),
                motion_group: mapping.motion_group.clone(),
                priority: MotionPriority::Force,
            };
        }
        AppliedEmotion {
            expression: self.spec.neutral_expression.clone(),
            motion_group: self.spec.neutral_motion_group.clone(),
            priority: MotionPriority::Normal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec() -> PersonaSpec {
        PersonaSpec::of_record()
    }

    fn tokens(rows: &[(&str, &str, f64)]) -> Vec<TokenTiming> {
        rows.iter()
            .map(|(text, ws, ts)| TokenTiming {
                text: text.to_string(),
                whitespace: ws.to_string(),
                start_ts: *ts,
            })
            .collect()
    }

    #[test]
    fn spec_of_record_loads_with_the_closed_set() {
        let spec = spec();
        assert_eq!(spec.tags().len(), 17);
        assert_eq!(spec.hold_seconds(), 3.0);
        assert_eq!(spec.neutral_expression(), "neutral");
        assert_eq!(spec.neutral_motion_group(), "Talking");
        let happy = spec.lookup("😊").unwrap();
        assert_eq!(happy.expression, "happy");
        assert_eq!(happy.motion_group, "Happy");
        let fire = spec.lookup("🔥").unwrap();
        assert_eq!(fire.expression, "passionate");
        assert_eq!(fire.motion_group, "Excited");
        // Identity: stable across loads, 64 lower-hex chars.
        assert_eq!(spec.id(), PersonaSpec::of_record().id());
        assert_eq!(spec.id().len(), 64);
        assert!(spec.id().chars().all(|c| c.is_ascii_hexdigit()));
    }

    #[test]
    fn round_trip_offset_zero_adjacent_and_plain() {
        let ex = extract_tags("[EMOTION:😊]Hello [EMOTION:😂]world");
        assert_eq!(ex.clean_text, "Hello world");
        assert_eq!(ex.markers.len(), 2);
        assert_eq!(
            ex.markers[0],
            EmotionMarker {
                offset: 0,
                tag: "😊".into()
            }
        );
        assert_eq!(
            ex.markers[1],
            EmotionMarker {
                offset: 6,
                tag: "😂".into()
            }
        );
        assert!(ex.warnings.is_empty());

        let toks = tokens(&[("Hello", " ", 0.0), ("world", "", 0.5)]);
        let (timed, cursor) = resolve_segment(&ex.markers, &toks, 0);
        assert_eq!(cursor, 11);
        assert_eq!(
            timed,
            vec![
                TimedEmotion {
                    t_s: 0.0,
                    tag: "😊".into()
                },
                TimedEmotion {
                    t_s: 0.5,
                    tag: "😂".into()
                },
            ]
        );

        // Adjacent tags share the offset and fire together.
        let ex = extract_tags("a[EMOTION:😊][EMOTION:🔥]b");
        assert_eq!(ex.clean_text, "ab");
        assert_eq!(ex.markers[0].offset, 1);
        assert_eq!(ex.markers[1].offset, 1);
        let toks = tokens(&[("ab", "", 2.0)]);
        let (timed, _) = resolve_segment(&ex.markers, &toks, 0);
        assert_eq!(timed.len(), 2);
        assert!(timed.iter().all(|t| t.t_s == 2.0));
    }

    #[test]
    fn round_trip_tag_in_a_later_segment_uses_the_cursor() {
        // Segment 1 cleans to "one two " (8 chars); the tag
        // sits at offset 9 of the whole cleaned text, inside
        // segment 2's first token.
        let ex = extract_tags("one two [EMOTION:🤔]three");
        assert_eq!(ex.clean_text, "one two three");
        assert_eq!(ex.markers[0].offset, 8);
        let seg1 = tokens(&[("one", " ", 0.0), ("two", " ", 0.4)]);
        let (timed, cursor) = resolve_segment(&ex.markers, &seg1, 0);
        assert!(timed.is_empty());
        assert_eq!(cursor, 8);
        let seg2 = tokens(&[("three", "", 1.0)]);
        let (timed, cursor) = resolve_segment(&ex.markers, &seg2, cursor);
        assert_eq!(cursor, 13);
        assert_eq!(
            timed,
            vec![TimedEmotion {
                t_s: 1.0,
                tag: "🤔".into()
            }]
        );
    }

    #[test]
    fn application_holds_three_seconds_then_reverts() {
        let mut state = EmotionState::new(spec());
        let applied = state.fire("😊", 10.0).unwrap();
        assert_eq!(applied.expression, "happy");
        assert_eq!(applied.motion_group, "Happy");
        assert_eq!(applied.priority, MotionPriority::Force);
        assert_eq!(state.at(12.9).expression, "happy");
        let reverted = state.at(13.0);
        assert_eq!(reverted.expression, "neutral");
        assert_eq!(reverted.motion_group, "Talking");
        assert_eq!(reverted.priority, MotionPriority::Normal);
        // A newer tag overrides before the hold expires.
        state.fire("😢", 11.0).unwrap();
        assert_eq!(state.at(12.5).expression, "sad");
        assert_eq!(state.at(13.5).expression, "sad");
        assert_eq!(state.at(14.0).expression, "neutral");
    }

    #[test]
    fn adversarial_unknown_runtime_tag_is_a_named_error() {
        let mut state = EmotionState::new(spec());
        let err = state.fire("🦄", 0.0).unwrap_err();
        assert_eq!(err.code(), "persona-emotion/unknown-tag");
        // State unchanged after the refused fire.
        assert_eq!(state.at(0.0).expression, "neutral");
        let err = spec().lookup("happy").unwrap_err();
        assert_eq!(err.code(), "persona-emotion/unknown-tag");
    }

    #[test]
    fn adversarial_malformed_specs_refused_by_name() {
        let cases: &[(&str, &str)] = &[
            ("not json", "persona-emotion/malformed"),
            (
                "{\"format\":\"other/9\",\"hold_seconds\":3.0,\"neutral\":{\"expression\":\"neutral\",\"motion_group\":\"Talking\"},\"tags\":[{\"tag\":\"😊\",\"expression\":\"happy\",\"motion_group\":\"Happy\"}]}",
                "persona-emotion/unsupported-format",
            ),
            (
                "{\"format\":\"persona-emotion/1\",\"hold_seconds\":0,\"neutral\":{\"expression\":\"neutral\",\"motion_group\":\"Talking\"},\"tags\":[{\"tag\":\"😊\",\"expression\":\"happy\",\"motion_group\":\"Happy\"}]}",
                "persona-emotion/bad-hold",
            ),
            (
                "{\"format\":\"persona-emotion/1\",\"hold_seconds\":-1,\"neutral\":{\"expression\":\"neutral\",\"motion_group\":\"Talking\"},\"tags\":[{\"tag\":\"😊\",\"expression\":\"happy\",\"motion_group\":\"Happy\"}]}",
                "persona-emotion/bad-hold",
            ),
            (
                "{\"format\":\"persona-emotion/1\",\"hold_seconds\":3.0,\"neutral\":{\"expression\":\"neutral\",\"motion_group\":\"Talking\"},\"tags\":[{\"tag\":\"🦄\",\"expression\":\"sparkly\",\"motion_group\":\"Happy\"}]}",
                "persona-emotion/tag-not-in-closed-set",
            ),
            (
                "{\"format\":\"persona-emotion/1\",\"hold_seconds\":3.0,\"neutral\":{\"expression\":\"neutral\",\"motion_group\":\"Talking\"},\"tags\":[{\"tag\":\"😊\",\"expression\":\"happy\",\"motion_group\":\"Happy\"},{\"tag\":\"😊\",\"expression\":\"happy\",\"motion_group\":\"Happy\"}]}",
                "persona-emotion/duplicate-tag",
            ),
            (
                "{\"format\":\"persona-emotion/1\",\"hold_seconds\":3.0,\"tags\":[{\"tag\":\"😊\",\"expression\":\"happy\",\"motion_group\":\"Happy\"}]}",
                "persona-emotion/malformed",
            ),
            (
                "{\"format\":\"persona-emotion/1\",\"hold_seconds\":3.0,\"neutral\":{\"expression\":\"neutral\",\"motion_group\":\"Talking\"},\"tags\":[]}",
                "persona-emotion/malformed",
            ),
        ];
        for (json, code) in cases {
            let err = PersonaSpec::load(json).unwrap_err();
            assert_eq!(err.code(), *code, "case: {json}");
        }
    }

    #[test]
    fn adversarial_empty_and_unterminated_tags() {
        // Empty tag: skipped with a warning, not recorded, and
        // left in the cleaned text (source semantics).
        let ex = extract_tags("hi [EMOTION:] there");
        assert!(ex.markers.is_empty());
        assert_eq!(ex.warnings.len(), 1);
        assert_eq!(ex.clean_text, "hi [EMOTION:] there");
        // Whitespace-only value behaves the same.
        let ex = extract_tags("[EMOTION:  ]x");
        assert!(ex.markers.is_empty());
        assert_eq!(ex.warnings.len(), 1);
        // Unterminated tag is not a tag.
        let ex = extract_tags("a [EMOTION:😊");
        assert!(ex.markers.is_empty());
        assert_eq!(ex.clean_text, "a [EMOTION:😊");
        // Plain text passes through untouched.
        let ex = extract_tags("nothing here");
        assert_eq!(ex.clean_text, "nothing here");
        assert!(ex.markers.is_empty() && ex.warnings.is_empty());
    }
}
