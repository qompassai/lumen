//! `text-table/1` — keyed text rows × N languages in one table.
//!
//! The lumen mirror of the localisation-table mechanism (programme
//! row M-09): keying, per-language column structure, pinned fallback
//! and validation behaviour. Mechanism only — this crate contains
//! no localised content. The contract of record is `SPEC.md` in
//! this crate; every refusal below is a named code from that spec.
//!
//! All public functions fail closed: invalid input produces a typed
//! [`TextError`], never a panic and never a partial result.

#![forbid(unsafe_code)]

use std::collections::{BTreeMap, HashSet};
use std::fmt;

use serde::{Deserialize, Serialize};

/// The format tag every `text-table/1` document carries.
pub const FORMAT: &str = "text-table/1";

/// Most language columns a table may declare.
pub const MAX_LANGUAGES: usize = 32;
/// Most rows in one scope (main table or one sub-table).
pub const MAX_ROWS: usize = 100_000;
/// Most sub-tables a table may carry.
pub const MAX_SUB_TABLES: usize = 64;
/// Longest accepted key, in characters.
pub const MAX_KEY_CHARS: usize = 128;
/// Longest accepted cell text, in characters.
pub const MAX_CELL_CHARS: usize = 8_192;

/// A typed refusal: a named code from SPEC.md plus a message that
/// names the offending key, language, or scope.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TextError {
    code: &'static str,
    message: String,
}

impl TextError {
    fn new(code: &'static str, message: String) -> Self {
        Self { code, message }
    }

    /// The refusal code of record (e.g. `LT-DUPLICATE-KEY`).
    pub fn code(&self) -> &'static str {
        self.code
    }
}

impl fmt::Display for TextError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for TextError {}

/// One keyed text row: a key plus its per-language cells.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Row {
    pub key: String,
    pub cells: BTreeMap<String, String>,
}

/// A named sub-table: the same row shape, inheriting the table's
/// language columns and default language.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SubTable {
    pub sub_table_id: String,
    pub rows: Vec<Row>,
}

/// A parsed, validated `text-table/1` document.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextTable {
    pub format: String,
    pub table_id: String,
    pub default_language: String,
    pub languages: Vec<String>,
    pub rows: Vec<Row>,
    #[serde(default)]
    pub sub_tables: Vec<SubTable>,
}

/// The pinned result of a lookup (SPEC §3): the text, the language
/// it actually came from, and whether the fallback path ran.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Lookup {
    pub text: String,
    pub language_used: String,
    pub fell_back: bool,
}

/// One language's missing-coverage entry (SPEC §4).
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct CoverageEntry {
    pub language: String,
    pub missing_keys: Vec<String>,
}

impl TextTable {
    /// Parse and validate a `text-table/1` document. The input must
    /// be in canonical form (SPEC §1); validation is fail-closed and
    /// the first violation, in document order, is the refusal.
    pub fn parse(input: &str) -> Result<TextTable, TextError> {
        let table: TextTable = serde_json::from_str(input).map_err(|e| {
            TextError::new("LT-SCHEMA", format!("malformed text-table document: {e}"))
        })?;
        table.validate()?;
        let canonical = table.to_canonical()?;
        if canonical != input {
            return Err(TextError::new(
                "LT-NON-CANONICAL",
                "document parses but is not in canonical form".to_string(),
            ));
        }
        Ok(table)
    }

    /// The canonical serialisation of this table (SPEC §1).
    pub fn to_canonical(&self) -> Result<String, TextError> {
        let value = serde_json::to_value(self).map_err(|e| {
            TextError::new("LT-SCHEMA", format!("cannot serialise table: {e}"))
        })?;
        let mut out = serde_json::to_string(&value).map_err(|e| {
            TextError::new("LT-SCHEMA", format!("cannot serialise table: {e}"))
        })?;
        out.push('\n');
        Ok(out)
    }

    fn validate(&self) -> Result<(), TextError> {
        if self.format != FORMAT {
            return Err(TextError::new(
                "LT-FORMAT",
                format!("format must be {FORMAT:?}, got {:?}", self.format),
            ));
        }
        if self.table_id.is_empty() {
            return Err(TextError::new(
                "LT-EMPTY-TABLE-ID",
                "table_id must be non-empty".to_string(),
            ));
        }
        if self.languages.is_empty() {
            return Err(TextError::new(
                "LT-EMPTY-LANGUAGES",
                "languages must declare at least one column".to_string(),
            ));
        }
        if self.languages.len() > MAX_LANGUAGES {
            return Err(TextError::new(
                "LT-UNBOUNDED",
                format!(
                    "languages declares {} columns, cap is {MAX_LANGUAGES}",
                    self.languages.len()
                ),
            ));
        }
        let mut seen_languages: HashSet<&str> = HashSet::new();
        for language in &self.languages {
            if language.is_empty() {
                return Err(TextError::new(
                    "LT-SCHEMA",
                    "language tags must be non-empty".to_string(),
                ));
            }
            if !seen_languages.insert(language.as_str()) {
                return Err(TextError::new(
                    "LT-DUPLICATE-LANGUAGE",
                    format!("language column {language:?} is declared twice"),
                ));
            }
        }
        let mut sorted = self.languages.clone();
        sorted.sort();
        if sorted != self.languages {
            return Err(TextError::new(
                "LT-LANGUAGE-ORDER",
                "languages must be declared in lexicographic order".to_string(),
            ));
        }
        if !seen_languages.contains(self.default_language.as_str()) {
            return Err(TextError::new(
                "LT-DEFAULT-NOT-DECLARED",
                format!(
                    "default_language {:?} is not a declared column",
                    self.default_language
                ),
            ));
        }
        if self.sub_tables.len() > MAX_SUB_TABLES {
            return Err(TextError::new(
                "LT-UNBOUNDED",
                format!(
                    "table carries {} sub-tables, cap is {MAX_SUB_TABLES}",
                    self.sub_tables.len()
                ),
            ));
        }
        self.validate_rows(&self.rows, "main")?;
        let mut seen_sub_tables: HashSet<&str> = HashSet::new();
        for sub in &self.sub_tables {
            if sub.sub_table_id.is_empty() {
                return Err(TextError::new(
                    "LT-SCHEMA",
                    "sub_table_id must be non-empty".to_string(),
                ));
            }
            if !seen_sub_tables.insert(sub.sub_table_id.as_str()) {
                return Err(TextError::new(
                    "LT-DUPLICATE-SUBTABLE",
                    format!("sub-table {:?} is declared twice", sub.sub_table_id),
                ));
            }
            self.validate_rows(&sub.rows, &sub.sub_table_id)?;
        }
        Ok(())
    }

    fn validate_rows(&self, rows: &[Row], scope: &str) -> Result<(), TextError> {
        if rows.len() > MAX_ROWS {
            return Err(TextError::new(
                "LT-UNBOUNDED",
                format!("scope {scope:?} carries {} rows, cap is {MAX_ROWS}", rows.len()),
            ));
        }
        let declared: HashSet<&str> = self.languages.iter().map(String::as_str).collect();
        let mut seen_keys: HashSet<&str> = HashSet::new();
        for row in rows {
            if row.key.is_empty() {
                return Err(TextError::new(
                    "LT-EMPTY-KEY",
                    format!("scope {scope:?} carries a row with an empty key"),
                ));
            }
            if row.key.chars().count() > MAX_KEY_CHARS {
                return Err(TextError::new(
                    "LT-KEY-TOO-LONG",
                    format!("key {:?} exceeds {MAX_KEY_CHARS} characters", row.key),
                ));
            }
            if !seen_keys.insert(row.key.as_str()) {
                return Err(TextError::new(
                    "LT-DUPLICATE-KEY",
                    format!("key {:?} is declared twice in scope {scope:?}", row.key),
                ));
            }
            for (language, text) in &row.cells {
                if !declared.contains(language.as_str()) {
                    return Err(TextError::new(
                        "LT-UNKNOWN-LANGUAGE-CELL",
                        format!(
                            "key {:?} carries a cell for undeclared language {language:?}",
                            row.key
                        ),
                    ));
                }
                if text.chars().count() > MAX_CELL_CHARS {
                    return Err(TextError::new(
                        "LT-CELL-TOO-LONG",
                        format!(
                            "key {:?} cell {language:?} exceeds {MAX_CELL_CHARS} characters",
                            row.key
                        ),
                    ));
                }
            }
            match row.cells.get(&self.default_language) {
                Some(text) if !text.is_empty() => {}
                _ => {
                    return Err(TextError::new(
                        "LT-DEFAULT-CELL-EMPTY",
                        format!(
                            "key {:?} has no non-empty cell for default language {:?}",
                            row.key, self.default_language
                        ),
                    ));
                }
            }
        }
        Ok(())
    }

    /// Look up `key` in the main scope (SPEC §3).
    pub fn lookup(&self, key: &str, language: &str) -> Result<Lookup, TextError> {
        self.lookup_in_rows(&self.rows, "main", key, language)
    }

    /// Look up `key` in a named sub-table (SPEC §3).
    pub fn lookup_in(
        &self,
        sub_table_id: &str,
        key: &str,
        language: &str,
    ) -> Result<Lookup, TextError> {
        let sub = self
            .sub_tables
            .iter()
            .find(|s| s.sub_table_id == sub_table_id)
            .ok_or_else(|| {
                TextError::new(
                    "LT-UNKNOWN-SUBTABLE",
                    format!("no sub-table named {sub_table_id:?}"),
                )
            })?;
        self.lookup_in_rows(&sub.rows, sub_table_id, key, language)
    }

    fn lookup_in_rows(
        &self,
        rows: &[Row],
        scope: &str,
        key: &str,
        language: &str,
    ) -> Result<Lookup, TextError> {
        if !self.languages.iter().any(|l| l == language) {
            return Err(TextError::new(
                "LT-UNKNOWN-LANGUAGE",
                format!("language {language:?} is not a declared column"),
            ));
        }
        let row = rows.iter().find(|r| r.key == key).ok_or_else(|| {
            TextError::new(
                "LT-UNKNOWN-KEY",
                format!("no row with key {key:?} in scope {scope:?}"),
            )
        })?;
        if let Some(text) = row.cells.get(language) {
            if !text.is_empty() {
                return Ok(Lookup {
                    text: text.clone(),
                    language_used: language.to_string(),
                    fell_back: false,
                });
            }
        }
        // Pinned fallback (SPEC §3 step 3): an absent or empty cell
        // resolves to the default-language cell, which validation
        // guarantees is present and non-empty.
        let text = row
            .cells
            .get(&self.default_language)
            .cloned()
            .unwrap_or_default();
        Ok(Lookup {
            text,
            language_used: self.default_language.clone(),
            fell_back: true,
        })
    }

    /// Missing-language coverage of the main scope (SPEC §4).
    pub fn coverage(&self) -> Vec<CoverageEntry> {
        self.coverage_of(&self.rows)
    }

    /// Missing-language coverage of a named sub-table (SPEC §4).
    pub fn coverage_in(&self, sub_table_id: &str) -> Result<Vec<CoverageEntry>, TextError> {
        let sub = self
            .sub_tables
            .iter()
            .find(|s| s.sub_table_id == sub_table_id)
            .ok_or_else(|| {
                TextError::new(
                    "LT-UNKNOWN-SUBTABLE",
                    format!("no sub-table named {sub_table_id:?}"),
                )
            })?;
        Ok(self.coverage_of(&sub.rows))
    }

    fn coverage_of(&self, rows: &[Row]) -> Vec<CoverageEntry> {
        self.languages
            .iter()
            .filter(|language| *language != &self.default_language)
            .map(|language| {
                let mut missing_keys: Vec<String> = rows
                    .iter()
                    .filter(|row| match row.cells.get(language) {
                        Some(text) => text.is_empty(),
                        None => true,
                    })
                    .map(|row| row.key.clone())
                    .collect();
                missing_keys.sort();
                CoverageEntry {
                    language: language.clone(),
                    missing_keys,
                }
            })
            .collect()
    }
}
