//! Minimal deterministic JSON: a parser for external documents
//! (motion guides, frozen clips) and a writer whose output is
//! byte-stable across runs and platforms.
//!
//! The writer formats numbers the way `JSON.stringify` does for the
//! ranges this programme produces: integral values below 1e21 print
//! without a decimal point, other values print in shortest round-trip
//! form. Object keys are emitted in stored order; callers that need a
//! canonical form sort keys before writing (see `freeze`).

use crate::{CoreError, CoreResult};

/// A parsed JSON value. Objects preserve insertion order.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Value>),
    Obj(Vec<(String, Value)>),
}

impl Value {
    /// Look up a key in an object value; the last occurrence wins,
    /// matching `JSON.parse` object semantics.
    pub fn get(&self, key: &str) -> Option<&Value> {
        match self {
            Value::Obj(pairs) => pairs.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Value::Num(n) => Some(*n),
            _ => None,
        }
    }

    pub fn as_str(&self) -> Option<&str> {
        match self {
            Value::Str(s) => Some(s),
            _ => None,
        }
    }

    pub fn as_arr(&self) -> Option<&[Value]> {
        match self {
            Value::Arr(items) => Some(items),
            _ => None,
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        match self {
            Value::Bool(b) => Some(*b),
            _ => None,
        }
    }
}

/// Parse a JSON document. Rejects trailing content, unterminated
/// strings, bad escapes, and non-finite number literals.
pub fn parse(text: &str) -> CoreResult<Value> {
    let bytes = text.as_bytes();
    let mut pos = 0usize;
    let value = parse_value(bytes, &mut pos)?;
    skip_ws(bytes, &mut pos);
    if pos != bytes.len() {
        return Err(CoreError::Json {
            offset: pos,
            message: "trailing content after document".to_string(),
        });
    }
    Ok(value)
}

fn err<T>(offset: usize, message: &str) -> CoreResult<T> {
    Err(CoreError::Json {
        offset,
        message: message.to_string(),
    })
}

fn skip_ws(bytes: &[u8], pos: &mut usize) {
    while *pos < bytes.len() && matches!(bytes[*pos], b' ' | b'\t' | b'\n' | b'\r') {
        *pos += 1;
    }
}

fn parse_value(bytes: &[u8], pos: &mut usize) -> CoreResult<Value> {
    skip_ws(bytes, pos);
    if *pos >= bytes.len() {
        return err(*pos, "unexpected end of input");
    }
    match bytes[*pos] {
        b'{' => parse_object(bytes, pos),
        b'[' => parse_array(bytes, pos),
        b'"' => Ok(Value::Str(parse_string(bytes, pos)?)),
        b't' => parse_literal(bytes, pos, "true", Value::Bool(true)),
        b'f' => parse_literal(bytes, pos, "false", Value::Bool(false)),
        b'n' => parse_literal(bytes, pos, "null", Value::Null),
        b'-' | b'0'..=b'9' => parse_number(bytes, pos),
        _ => err(*pos, "unexpected character"),
    }
}

fn parse_literal(bytes: &[u8], pos: &mut usize, lit: &str, value: Value) -> CoreResult<Value> {
    if bytes[*pos..].starts_with(lit.as_bytes()) {
        *pos += lit.len();
        Ok(value)
    } else {
        err(*pos, "invalid literal")
    }
}

fn parse_number(bytes: &[u8], pos: &mut usize) -> CoreResult<Value> {
    let start = *pos;
    if *pos < bytes.len() && bytes[*pos] == b'-' {
        *pos += 1;
    }
    while *pos < bytes.len()
        && matches!(bytes[*pos], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
    {
        *pos += 1;
    }
    let text = std::str::from_utf8(&bytes[start..*pos]).unwrap_or("");
    match text.parse::<f64>() {
        Ok(n) if n.is_finite() => Ok(Value::Num(n)),
        _ => err(start, "invalid number"),
    }
}

fn parse_string(bytes: &[u8], pos: &mut usize) -> CoreResult<String> {
    // Caller guarantees bytes[*pos] == b'"'.
    *pos += 1;
    let mut out = String::new();
    loop {
        if *pos >= bytes.len() {
            return err(*pos, "unterminated string");
        }
        match bytes[*pos] {
            b'"' => {
                *pos += 1;
                return Ok(out);
            }
            b'\\' => {
                *pos += 1;
                if *pos >= bytes.len() {
                    return err(*pos, "unterminated escape");
                }
                let e = bytes[*pos];
                *pos += 1;
                match e {
                    b'"' => out.push('"'),
                    b'\\' => out.push('\\'),
                    b'/' => out.push('/'),
                    b'b' => out.push('\u{0008}'),
                    b'f' => out.push('\u{000C}'),
                    b'n' => out.push('\n'),
                    b'r' => out.push('\r'),
                    b't' => out.push('\t'),
                    b'u' => {
                        let hi = parse_hex4(bytes, pos)?;
                        if (0xD800..0xDC00).contains(&hi) {
                            // High surrogate: require a low surrogate escape.
                            if *pos + 1 < bytes.len()
                                && bytes[*pos] == b'\\'
                                && bytes[*pos + 1] == b'u'
                            {
                                *pos += 2;
                                let lo = parse_hex4(bytes, pos)?;
                                if !(0xDC00..0xE000).contains(&lo) {
                                    return err(*pos, "invalid low surrogate");
                                }
                                let cp = 0x10000 + ((hi - 0xD800) << 10) + (lo - 0xDC00);
                                out.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                            } else {
                                return err(*pos, "unpaired high surrogate");
                            }
                        } else if (0xDC00..0xE000).contains(&hi) {
                            return err(*pos, "unpaired low surrogate");
                        } else {
                            out.push(char::from_u32(hi).unwrap_or('\u{FFFD}'));
                        }
                    }
                    _ => return err(*pos, "invalid escape"),
                }
            }
            0x00..=0x1F => return err(*pos, "raw control character in string"),
            _ => {
                // Copy one UTF-8 encoded character verbatim.
                let s = std::str::from_utf8(&bytes[*pos..]).map_err(|_| CoreError::Json {
                    offset: *pos,
                    message: "invalid utf-8 in string".to_string(),
                })?;
                let ch = s.chars().next().unwrap_or('\u{FFFD}');
                out.push(ch);
                *pos += ch.len_utf8();
            }
        }
    }
}

fn parse_hex4(bytes: &[u8], pos: &mut usize) -> CoreResult<u32> {
    if *pos + 4 > bytes.len() {
        return err(*pos, "short unicode escape");
    }
    let text = std::str::from_utf8(&bytes[*pos..*pos + 4]).unwrap_or("");
    match u32::from_str_radix(text, 16) {
        Ok(v) => {
            *pos += 4;
            Ok(v)
        }
        Err(_) => err(*pos, "invalid unicode escape"),
    }
}

fn parse_array(bytes: &[u8], pos: &mut usize) -> CoreResult<Value> {
    *pos += 1; // consume '['
    let mut items = Vec::new();
    skip_ws(bytes, pos);
    if *pos < bytes.len() && bytes[*pos] == b']' {
        *pos += 1;
        return Ok(Value::Arr(items));
    }
    loop {
        items.push(parse_value(bytes, pos)?);
        skip_ws(bytes, pos);
        if *pos >= bytes.len() {
            return err(*pos, "unterminated array");
        }
        match bytes[*pos] {
            b',' => *pos += 1,
            b']' => {
                *pos += 1;
                return Ok(Value::Arr(items));
            }
            _ => return err(*pos, "expected ',' or ']' in array"),
        }
    }
}

fn parse_object(bytes: &[u8], pos: &mut usize) -> CoreResult<Value> {
    *pos += 1; // consume '{'
    let mut pairs = Vec::new();
    skip_ws(bytes, pos);
    if *pos < bytes.len() && bytes[*pos] == b'}' {
        *pos += 1;
        return Ok(Value::Obj(pairs));
    }
    loop {
        skip_ws(bytes, pos);
        if *pos >= bytes.len() || bytes[*pos] != b'"' {
            return err(*pos, "expected object key");
        }
        let key = parse_string(bytes, pos)?;
        skip_ws(bytes, pos);
        if *pos >= bytes.len() || bytes[*pos] != b':' {
            return err(*pos, "expected ':' in object");
        }
        *pos += 1;
        let value = parse_value(bytes, pos)?;
        pairs.push((key, value));
        skip_ws(bytes, pos);
        if *pos >= bytes.len() {
            return err(*pos, "unterminated object");
        }
        match bytes[*pos] {
            b',' => *pos += 1,
            b'}' => {
                *pos += 1;
                return Ok(Value::Obj(pairs));
            }
            _ => return err(*pos, "expected ',' or '}' in object"),
        }
    }
}

/// Format a finite `f64` the way `JSON.stringify` does for the ranges
/// this programme produces: integral values with magnitude below 1e21
/// print as integers; everything else prints in shortest round-trip
/// form (Rust's `Display` for `f64` is already shortest round-trip,
/// but never uses exponent notation, so large/small magnitudes are
/// normalised to the JS exponent form where JS would use one).
pub fn js_number(v: f64) -> String {
    assert!(v.is_finite(), "js_number requires a finite value");
    if v == v.trunc() && v.abs() < 1e21 {
        return format!("{}", v as i64);
    }
    let plain = format!("{v}");
    if v.abs() >= 1e21 || (v != 0.0 && v.abs() < 1e-6) {
        // JS switches to exponent form outside [1e-6, 1e21).
        let exp = format!("{v:e}");
        // Rust gives "1e21"; JS gives "1e+21".
        match exp.split_once('e') {
            Some((mantissa, exponent)) => {
                let e: i64 = exponent.parse().unwrap_or(0);
                if e >= 0 {
                    return format!("{mantissa}e+{e}");
                }
                return format!("{mantissa}e{e}");
            }
            None => return exp,
        }
    }
    plain
}

/// Escape a string for inclusion in a JSON document, matching
/// `JSON.stringify`: quotes, backslash, and control characters are
/// escaped; other characters pass through as UTF-8.
pub fn escape_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// Serialise a value compactly (no whitespace), keys in stored order.
pub fn write_compact(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, 0, false, &mut out);
    out
}

/// Serialise a value with two-space indentation, matching
/// `JSON.stringify(value, null, 2)` layout (used for atlas.json).
pub fn write_pretty(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, 0, true, &mut out);
    out
}

fn write_value(value: &Value, depth: usize, pretty: bool, out: &mut String) {
    match value {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Num(n) => out.push_str(&js_number(*n)),
        Value::Str(s) => out.push_str(&escape_string(s)),
        Value::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push('[');
            for (idx, item) in items.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    out.push_str(&"  ".repeat(depth + 1));
                }
                write_value(item, depth + 1, pretty, out);
            }
            if pretty {
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
            }
            out.push(']');
        }
        Value::Obj(pairs) => {
            if pairs.is_empty() {
                out.push_str("{}");
                return;
            }
            out.push('{');
            for (idx, (key, val)) in pairs.iter().enumerate() {
                if idx > 0 {
                    out.push(',');
                }
                if pretty {
                    out.push('\n');
                    out.push_str(&"  ".repeat(depth + 1));
                }
                out.push_str(&escape_string(key));
                out.push(':');
                if pretty {
                    out.push(' ');
                }
                write_value(val, depth + 1, pretty, out);
            }
            if pretty {
                out.push('\n');
                out.push_str(&"  ".repeat(depth));
            }
            out.push('}');
        }
    }
}
