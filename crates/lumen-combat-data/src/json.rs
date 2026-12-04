//! Strict JSON subset for estate data documents.
//!
//! The combat-data formats are field-strict JSON documents (the same
//! discipline as `torogao-motion-clip/1`): objects, arrays, strings,
//! integers, booleans and null — nothing else. Floats and exponents are
//! refused at the lexer (`NonIntegerNumber`): every quantity in these
//! formats is an integer count of frames or a milli fixed-point value,
//! so a decimal point in a document is always an authoring error.
//!
//! Bounds: documents are at most [`MAX_DOC_BYTES`], nesting at most
//! [`MAX_DEPTH`], strings at most [`MAX_STRING_BYTES`]. Duplicate object
//! keys are refused (`DuplicateKey`). The writer emits the canonical
//! form: compact separators, object keys in stored order (parsers store
//! keys in the format's canonical field order), minimal string escapes.

use crate::error::CombatError;

/// Maximum accepted document size, in bytes.
pub const MAX_DOC_BYTES: usize = 1 << 20;
/// Maximum nesting depth of arrays/objects.
pub const MAX_DEPTH: usize = 32;
/// Maximum length of one string value, in bytes.
pub const MAX_STRING_BYTES: usize = 512;

/// A parsed JSON value. Object entries keep insertion order; format
/// parsers consume them by name and reject leftovers, so order in a
/// source document is free — canonical order is imposed at write time.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
    Null,
    Bool(bool),
    Int(i64),
    Str(String),
    Array(Vec<Value>),
    Object(Vec<(String, Value)>),
}

impl Value {
    /// Look up `key` in an object value; `None` for non-objects/absent.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Object(entries) => entries.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_int(&self) -> Option<i64> {
        match self {
            Value::Int(n) => Some(*n),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_array(&self) -> Option<&[Value]> {
        match self {
            Value::Array(items) => Some(items),
            _ => None,
        }
    }

    #[must_use]
    pub fn as_object(&self) -> Option<&[(String, Value)]> {
        match self {
            Value::Object(entries) => Some(entries),
            _ => None,
        }
    }
}

/// Parse a document in the strict subset. First failure wins.
/// # Errors
///
/// Returns a [`CombatError`] naming the first lexical refusal.
pub fn parse(text: &str) -> Result<Value, CombatError> {
    if text.len() > MAX_DOC_BYTES {
        return Err(CombatError::DocumentTooLarge { bytes: text.len() });
    }
    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    parser.skip_ws();
    let value = parser.value(0)?;
    parser.skip_ws();
    if parser.pos != parser.bytes.len() {
        return Err(CombatError::TrailingContent { offset: parser.pos });
    }
    Ok(value)
}

/// Serialise a value in canonical form.
#[must_use]
pub fn write(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

fn write_value(value: &Value, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(true) => out.push_str("true"),
        Value::Bool(false) => out.push_str("false"),
        Value::Int(n) => out.push_str(&n.to_string()),
        Value::Str(s) => write_string(s, out),
        Value::Array(items) => {
            out.push('[');
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(entries) => {
            out.push('{');
            for (i, (key, val)) in entries.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_string(key, out);
                out.push(':');
                write_value(val, out);
            }
            out.push('}');
        }
    }
}

fn write_string(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                const HEX: &[u8; 16] = b"0123456789abcdef";
                let v = c as u32;
                out.push_str("\\u");
                for shift in [12, 8, 4, 0] {
                    out.push(HEX[((v >> shift) & 0xF) as usize] as char);
                }
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn skip_ws(&mut self) {
        while let Some(&b) = self.bytes.get(self.pos) {
            if matches!(b, b' ' | b'\t' | b'\n' | b'\r') {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn peek(&self) -> Option<u8> {
        self.bytes.get(self.pos).copied()
    }

    fn value(&mut self, depth: usize) -> Result<Value, CombatError> {
        if depth > MAX_DEPTH {
            return Err(CombatError::NestingTooDeep { depth });
        }
        match self.peek() {
            Some(b'{') => self.object(depth),
            Some(b'[') => self.array(depth),
            Some(b'"') => Ok(Value::Str(self.string()?)),
            Some(b't') => self.literal("true", Value::Bool(true)),
            Some(b'f') => self.literal("false", Value::Bool(false)),
            Some(b'n') => self.literal("null", Value::Null),
            Some(b'-' | b'0'..=b'9') => self.number(),
            _ => Err(CombatError::UnexpectedByte { offset: self.pos }),
        }
    }

    fn literal(&mut self, text: &str, value: Value) -> Result<Value, CombatError> {
        if self.bytes[self.pos..].starts_with(text.as_bytes()) {
            self.pos += text.len();
            Ok(value)
        } else {
            Err(CombatError::UnexpectedByte { offset: self.pos })
        }
    }

    fn number(&mut self) -> Result<Value, CombatError> {
        let start = self.pos;
        if self.peek() == Some(b'-') {
            self.pos += 1;
        }
        let digits_start = self.pos;
        while matches!(self.peek(), Some(b'0'..=b'9')) {
            self.pos += 1;
        }
        if self.pos == digits_start {
            return Err(CombatError::UnexpectedByte { offset: start });
        }
        if matches!(self.peek(), Some(b'.' | b'e' | b'E')) {
            return Err(CombatError::NonIntegerNumber { offset: start });
        }
        let text = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| CombatError::UnexpectedByte { offset: start })?;
        text.parse::<i64>()
            .map(Value::Int)
            .map_err(|_| CombatError::NumberOutOfRange { offset: start })
    }

    fn string(&mut self) -> Result<String, CombatError> {
        debug_assert_eq!(self.peek(), Some(b'"'));
        self.pos += 1;
        let mut out = String::new();
        loop {
            let byte = self.peek().ok_or(CombatError::UnterminatedString)?;
            self.pos += 1;
            match byte {
                b'"' => break,
                b'\\' => out.push(self.escape()?),
                0x00..=0x1F => return Err(CombatError::ControlInString { offset: self.pos }),
                _ => {
                    // Re-decode the full UTF-8 char starting at this byte.
                    let start = self.pos - 1;
                    let len = utf8_len(byte);
                    let end = start + len;
                    let chunk = self
                        .bytes
                        .get(start..end)
                        .ok_or(CombatError::UnexpectedByte { offset: start })?;
                    let s = std::str::from_utf8(chunk)
                        .map_err(|_| CombatError::UnexpectedByte { offset: start })?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
            if out.len() > MAX_STRING_BYTES {
                return Err(CombatError::StringTooLong { bytes: out.len() });
            }
        }
        Ok(out)
    }

    fn escape(&mut self) -> Result<char, CombatError> {
        let byte = self.peek().ok_or(CombatError::UnterminatedString)?;
        self.pos += 1;
        let ch = match byte {
            b'"' => '"',
            b'\\' => '\\',
            b'/' => '/',
            b'b' => '\u{0008}',
            b'f' => '\u{000C}',
            b'n' => '\n',
            b'r' => '\r',
            b't' => '\t',
            b'u' => {
                let mut code: u32 = 0;
                for _ in 0..4 {
                    let digit = self.peek().ok_or(CombatError::UnterminatedString)?;
                    self.pos += 1;
                    let val = (digit as char)
                        .to_digit(16)
                        .ok_or(CombatError::BadUnicodeEscape { offset: self.pos })?;
                    code = code * 16 + val;
                }
                char::from_u32(code).ok_or(CombatError::BadUnicodeEscape { offset: self.pos })?
            }
            _ => return Err(CombatError::BadEscape { offset: self.pos }),
        };
        Ok(ch)
    }

    fn array(&mut self, depth: usize) -> Result<Value, CombatError> {
        self.pos += 1; // consume '['
        let mut items = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b']') {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            self.skip_ws();
            items.push(self.value(depth + 1)?);
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b']') => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => return Err(CombatError::UnexpectedByte { offset: self.pos }),
            }
        }
    }

    fn object(&mut self, depth: usize) -> Result<Value, CombatError> {
        self.pos += 1; // consume '{'
        let mut entries: Vec<(String, Value)> = Vec::new();
        self.skip_ws();
        if self.peek() == Some(b'}') {
            self.pos += 1;
            return Ok(Value::Object(entries));
        }
        loop {
            self.skip_ws();
            if self.peek() != Some(b'"') {
                return Err(CombatError::UnexpectedByte { offset: self.pos });
            }
            let key = self.string()?;
            if entries.iter().any(|(k, _)| *k == key) {
                return Err(CombatError::DuplicateKey { key });
            }
            self.skip_ws();
            if self.peek() != Some(b':') {
                return Err(CombatError::UnexpectedByte { offset: self.pos });
            }
            self.pos += 1;
            self.skip_ws();
            let val = self.value(depth + 1)?;
            entries.push((key, val));
            self.skip_ws();
            match self.peek() {
                Some(b',') => self.pos += 1,
                Some(b'}') => {
                    self.pos += 1;
                    return Ok(Value::Object(entries));
                }
                _ => return Err(CombatError::UnexpectedByte { offset: self.pos }),
            }
        }
    }
}

fn utf8_len(first: u8) -> usize {
    match first {
        0x00..=0x7F => 1,
        0xC0..=0xDF => 2,
        0xE0..=0xEF => 3,
        _ => 4,
    }
}
