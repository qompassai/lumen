//! Canonical JSON, per `lvn-script/1` §9: object keys sorted
//! lexicographically, arrays in semantic order, floats as the
//! shortest decimal that round-trips to the identical binary64,
//! integers never rendered with a fraction, minimal escapes.
//! Parsing is exactly-rounded (the std f64 parser) and refuses
//! duplicate keys, non-finite numbers, and trailing content.

use crate::error::{LvnResult, refuse};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// Maximum nesting depth accepted by the document parser.
pub const DOCUMENT_DEPTH_MAX: usize = 128;
/// Maximum document size accepted by the document parser (bytes).
pub const DOCUMENT_BYTES_MAX: usize = 4 * 1024 * 1024;

/// A JSON value in canonical form. Objects are BTreeMaps, so
/// key order is canonical by construction.
#[derive(Debug, Clone, PartialEq)]
pub enum Json {
    /// JSON null.
    Null,
    /// JSON boolean.
    Bool(bool),
    /// JSON integer (never serialized with a fraction).
    Int(i64),
    /// JSON number held as binary64; must be finite.
    Float(f64),
    /// JSON string.
    Str(String),
    /// JSON array, semantic order.
    Arr(Vec<Json>),
    /// JSON object, keys sorted.
    Obj(BTreeMap<String, Json>),
}

impl Json {
    /// Look up a key on an object value.
    pub fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(map) => map.get(key),
            _ => None,
        }
    }

    /// This value as a string slice, if it is a string.
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Json::Str(s) => Some(s),
            _ => None,
        }
    }

    /// This value as an array slice, if it is an array.
    pub fn as_arr(&self) -> Option<&[Json]> {
        match self {
            Json::Arr(items) => Some(items),
            _ => None,
        }
    }

    /// This value as i64, if it is an integer.
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Json::Int(v) => Some(*v),
            _ => None,
        }
    }

    /// Serialize to canonical bytes.
    pub fn to_canonical(&self) -> String {
        let mut out = String::new();
        self.write_canonical(&mut out);
        out
    }

    fn write_canonical(&self, out: &mut String) {
        match self {
            Json::Null => out.push_str("null"),
            Json::Bool(true) => out.push_str("true"),
            Json::Bool(false) => out.push_str("false"),
            Json::Int(v) => {
                let _ = write!(out, "{v}");
            }
            Json::Float(v) => out.push_str(&format_float(*v)),
            Json::Str(s) => write_json_string(s, out),
            Json::Arr(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    item.write_canonical(out);
                }
                out.push(']');
            }
            Json::Obj(map) => {
                out.push('{');
                for (i, (key, value)) in map.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write_json_string(key, out);
                    out.push(':');
                    value.write_canonical(out);
                }
                out.push('}');
            }
        }
    }
}

/// Format a finite binary64 as the shortest decimal that
/// round-trips to the identical value. Rust's `Display` for
/// f64 is exactly that representation. Integers-valued floats
/// render without a fraction (`400`, never `400.0`).
pub fn format_float(value: f64) -> String {
    debug_assert!(value.is_finite());
    format!("{value}")
}

fn write_json_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                let _ = write!(out, "\\u{:04x}", ch as u32);
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

/// Parse a canonical JSON document. Refuses (by name) anything
/// malformed, oversized, too deep, or carrying duplicate keys.
pub fn parse_document(bytes: &str) -> LvnResult<Json> {
    if bytes.len() > DOCUMENT_BYTES_MAX {
        return refuse("MalformedDocument", "document exceeds size bound");
    }
    let mut parser = Parser {
        chars: bytes.chars().collect(),
        pos: 0,
    };
    let value = parser.parse_value(0)?;
    parser.skip_ws();
    if parser.pos != parser.chars.len() {
        return refuse("MalformedDocument", "trailing content after document");
    }
    Ok(value)
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let ch = self.peek();
        if ch.is_some() {
            self.pos += 1;
        }
        ch
    }

    fn skip_ws(&mut self) {
        while matches!(self.peek(), Some(' ' | '\t' | '\n' | '\r')) {
            self.pos += 1;
        }
    }

    fn expect(&mut self, want: char) -> LvnResult<()> {
        self.skip_ws();
        if self.bump() == Some(want) {
            Ok(())
        } else {
            refuse("MalformedDocument", format!("expected '{want}'"))
        }
    }

    fn parse_value(&mut self, depth: usize) -> LvnResult<Json> {
        if depth > DOCUMENT_DEPTH_MAX {
            return refuse("MalformedDocument", "document nesting too deep");
        }
        self.skip_ws();
        match self.peek() {
            Some('{') => self.parse_object(depth),
            Some('[') => self.parse_array(depth),
            Some('"') => Ok(Json::Str(self.parse_string()?)),
            Some('t') => self.parse_lit("true", Json::Bool(true)),
            Some('f') => self.parse_lit("false", Json::Bool(false)),
            Some('n') => self.parse_lit("null", Json::Null),
            Some(ch) if ch == '-' || ch.is_ascii_digit() => self.parse_number(),
            _ => refuse("MalformedDocument", "unexpected character"),
        }
    }

    fn parse_lit(&mut self, lit: &str, value: Json) -> LvnResult<Json> {
        for want in lit.chars() {
            if self.bump() != Some(want) {
                return refuse("MalformedDocument", "bad literal");
            }
        }
        Ok(value)
    }

    fn parse_object(&mut self, depth: usize) -> LvnResult<Json> {
        self.expect('{')?;
        let mut map = BTreeMap::new();
        self.skip_ws();
        if self.peek() == Some('}') {
            self.pos += 1;
            return Ok(Json::Obj(map));
        }
        loop {
            self.skip_ws();
            let key = self.parse_string()?;
            self.expect(':')?;
            let value = self.parse_value(depth + 1)?;
            if map.insert(key.clone(), value).is_some() {
                return refuse("MalformedDocument", format!("duplicate key '{key}'"));
            }
            self.skip_ws();
            match self.bump() {
                Some(',') => {}
                Some('}') => return Ok(Json::Obj(map)),
                _ => return refuse("MalformedDocument", "expected ',' or '}'"),
            }
        }
    }

    fn parse_array(&mut self, depth: usize) -> LvnResult<Json> {
        self.expect('[')?;
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(']') {
            self.pos += 1;
            return Ok(Json::Arr(items));
        }
        loop {
            items.push(self.parse_value(depth + 1)?);
            self.skip_ws();
            match self.bump() {
                Some(',') => {}
                Some(']') => return Ok(Json::Arr(items)),
                _ => return refuse("MalformedDocument", "expected ',' or ']'"),
            }
        }
    }

    fn parse_string(&mut self) -> LvnResult<String> {
        if self.bump() != Some('"') {
            return refuse("MalformedDocument", "expected string");
        }
        let mut out = String::new();
        loop {
            match self.bump() {
                None => return refuse("MalformedDocument", "unterminated string"),
                Some('"') => return Ok(out),
                Some('\\') => self.parse_escape(&mut out)?,
                Some(ch) if (ch as u32) < 0x20 => {
                    return refuse("MalformedDocument", "raw control char in string");
                }
                Some(ch) => out.push(ch),
            }
        }
    }

    fn parse_escape(&mut self, out: &mut String) -> LvnResult<()> {
        match self.bump() {
            Some('"') => out.push('"'),
            Some('\\') => out.push('\\'),
            Some('/') => out.push('/'),
            Some('b') => out.push('\u{0008}'),
            Some('f') => out.push('\u{000C}'),
            Some('n') => out.push('\n'),
            Some('r') => out.push('\r'),
            Some('t') => out.push('\t'),
            Some('u') => {
                let hi = self.parse_hex4()?;
                if (0xD800..0xDC00).contains(&hi) {
                    if self.bump() != Some('\\') || self.bump() != Some('u') {
                        return refuse("MalformedDocument", "lone surrogate");
                    }
                    let lo = self.parse_hex4()?;
                    let cp = 0x10000 + (((hi - 0xD800) as u32) << 10) + (lo as u32 - 0xDC00);
                    out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                } else {
                    out.push(char::from_u32(hi as u32).unwrap_or('\u{FFFD}'));
                }
            }
            _ => return refuse("MalformedDocument", "bad escape"),
        }
        Ok(())
    }

    fn parse_hex4(&mut self) -> LvnResult<u16> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let ch = self.bump().ok_or_else(|| {
                crate::error::LvnError::new("MalformedDocument", "short unicode escape")
            })?;
            let digit = ch
                .to_digit(16)
                .ok_or_else(|| crate::error::LvnError::new("MalformedDocument", "bad hex"))?;
            value = value * 16 + digit as u16;
        }
        Ok(value)
    }

    fn parse_number(&mut self) -> LvnResult<Json> {
        let start = self.pos;
        if self.peek() == Some('-') {
            self.pos += 1;
        }
        let mut is_float = false;
        while let Some(ch) = self.peek() {
            match ch {
                '0'..='9' => self.pos += 1,
                '.' | 'e' | 'E' | '+' | '-' => {
                    is_float = true;
                    self.pos += 1;
                }
                _ => break,
            }
        }
        let text: String = self.chars[start..self.pos].iter().collect();
        if !is_float && let Ok(v) = text.parse::<i64>() {
            return Ok(Json::Int(v));
        }
        match text.parse::<f64>() {
            Ok(v) if v.is_finite() => Ok(Json::Float(v)),
            _ => refuse("MalformedDocument", format!("bad number '{text}'")),
        }
    }
}
