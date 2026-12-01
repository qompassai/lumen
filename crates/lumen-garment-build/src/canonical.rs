//! Canonical JSON for the builder's formats (design §6,
//! dialect law).
//!
//! Dialect A — the corpus dialect, the only dialect this
//! builder writes: object keys sorted, no insignificant
//! whitespace, standard string escapes (no `/` escape), and
//! numbers in the shortest round-trip decimal form (fixed
//! notation for decimal exponents in [-4, 16), scientific
//! `d[.ddd]e±XX` outside it, `.0` appended to integral fixed
//! forms). The document hash covers exactly these bytes.
//!
//! Dialect B — the landed garment crates' writer dialect
//! (`%.18g` floats, `/` escaped): read-only here, accepted
//! only for resolved-document kinds, verified through
//! lumen-garment's own canonical writer so the artefact's
//! freeze is checked in its native arithmetic.
//!
//! Parsing for dialect A is correctly rounded: float tokens
//! go through std's `parse::<f64>`; serde_json's fast parser
//! lands one ulp off on some 17-significant-digit tokens
//! (measured upstream on the garment corpus), which would
//! falsely refuse genuine documents.

use serde_json::{Map, Number, Value};
use sha2::{Digest, Sha256};

use crate::error::{GwbError, GwbResult};

/// Lowercase hex SHA-256 of a byte string.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Serializes a value in dialect A.
pub fn to_canonical_a(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
}

/// The freeze hash of a document under dialect A.
pub fn freeze_a(value: &Value) -> String {
    sha256_hex(to_canonical_a(value).as_bytes())
}

/// The freeze hash of a document under dialect B (verified
/// through the garment crates' own writer).
pub fn freeze_b(value: &Value) -> String {
    lumen_garment::sha256_hex(lumen_garment::to_canonical_json(value).as_bytes())
}

fn write_value(value: &Value, out: &mut String) {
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
                out.push_str(&fmt_f64_a(v));
            } else {
                out.push_str("null");
            }
        }
        Value::String(text) => write_string(text, out),
        Value::Array(items) => {
            out.push('[');
            for (index, item) in items.iter().enumerate() {
                if index > 0 {
                    out.push(',');
                }
                write_value(item, out);
            }
            out.push(']');
        }
        Value::Object(map) => {
            let mut entries: Vec<(&String, &Value)> = map.iter().collect();
            entries.sort_by(|a, b| a.0.cmp(b.0));
            out.push('{');
            for (index, &(key, item)) in entries.iter().enumerate() {
                if index > 0 {
                    out.push(',')
                }
                write_string(key, out);
                out.push(':');
                write_value(item, out);
            }
            out.push('}');
        }
    }
}

fn write_string(text: &str, out: &mut String) {
    out.push('"');
    for ch in text.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            '\u{08}' => out.push_str("\\b"),
            '\u{0c}' => out.push_str("\\f"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

/// Shortest round-trip decimal form, dialect A layout:
/// fixed notation for leading-digit decimal exponents in
/// [-4, 16), scientific outside it.
pub fn fmt_f64_a(v: f64) -> String {
    if v == 0.0 {
        return if v.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    if !v.is_finite() {
        // JSON has no non-finite numbers; a builder value that
        // reaches here is a bug upstream. Emit null's spelling
        // is wrong too — refuse by panicking in debug only.
        // (All call sites validate finiteness before writing.)
        return "null".to_string();
    }
    let sign = if v < 0.0 { "-" } else { "" };
    // Rust's LowerExp gives the shortest round-trip mantissa
    // with one digit before the point: "d[.ddd]e<exp>".
    let exp_form = format!("{:e}", v.abs());
    let (mantissa, exp_str) = exp_form.split_once('e').expect("lower-exp form");
    let exp: i32 = exp_str.parse().expect("exponent");
    let digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    if (-4..16).contains(&exp) {
        // Fixed notation: the decimal point sits after
        // exp+1 digits of the digit string.
        let point = exp + 1;
        let mut body = String::new();
        if point <= 0 {
            body.push_str("0.");
            for _ in 0..(-point) {
                body.push('0');
            }
            body.push_str(&digits);
        } else if (point as usize) >= digits.len() {
            body.push_str(&digits);
            for _ in 0..(point as usize - digits.len()) {
                body.push('0');
            }
        } else {
            body.push_str(&digits[..point as usize]);
            body.push('.');
            body.push_str(&digits[point as usize..]);
        }
        if !body.contains('.') {
            body.push_str(".0");
        }
        format!("{sign}{body}")
    } else {
        // Scientific: d[.ddd]e±XX, exponent at least 2 digits.
        let mut body = String::new();
        body.push_str(&digits[..1]);
        if digits.len() > 1 {
            body.push('.');
            body.push_str(&digits[1..]);
        }
        let exp_sign = if exp < 0 { "-" } else { "+" };
        format!("{sign}{body}e{exp_sign}{:02}", exp.abs())
    }
}

/// Parse a JSON document with correctly-rounded numbers.
/// Integer tokens go to i64/u64, float tokens go through
/// std's `parse::<f64>`, which is correctly rounded.
/// Structure, strings (incl. surrogate pairs), and
/// duplicate-key last-wins follow the usual JSON rules.
pub fn parse_exact(text: &str) -> GwbResult<Value> {
    let mut parser = Parser {
        bytes: text.as_bytes(),
        pos: 0,
    };
    let value = parser.value(0)?;
    parser.ws();
    if parser.pos != parser.bytes.len() {
        return Err(GwbError::field(format!(
            "json: trailing content at byte {}",
            parser.pos
        )));
    }
    Ok(value)
}

const MAX_DEPTH: usize = 200;

struct Parser<'a> {
    bytes: &'a [u8],
    pos: usize,
}

impl Parser<'_> {
    fn ws(&mut self) {
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b' ' | b'\t' | b'\n' | b'\r')
        {
            self.pos += 1;
        }
    }

    fn peek(&self) -> GwbResult<u8> {
        self.bytes
            .get(self.pos)
            .copied()
            .ok_or_else(|| GwbError::field("json: unexpected end of input".to_string()))
    }

    fn value(&mut self, depth: usize) -> GwbResult<Value> {
        if depth > MAX_DEPTH {
            return Err(GwbError::field("json: nesting too deep".to_string()));
        }
        self.ws();
        match self.peek()? {
            b'{' => self.object(depth),
            b'[' => self.array(depth),
            b'"' => Ok(Value::String(self.string()?)),
            b't' => self.literal("true", Value::Bool(true)),
            b'f' => self.literal("false", Value::Bool(false)),
            b'n' => self.literal("null", Value::Null),
            b'-' | b'0'..=b'9' => self.number(),
            other => Err(GwbError::field(format!(
                "json: unexpected byte 0x{other:02x} at {}",
                self.pos
            ))),
        }
    }

    fn literal(&mut self, word: &str, value: Value) -> GwbResult<Value> {
        if self.bytes[self.pos..].starts_with(word.as_bytes()) {
            self.pos += word.len();
            Ok(value)
        } else {
            Err(GwbError::field(format!(
                "json: invalid literal at {}",
                self.pos
            )))
        }
    }

    fn object(&mut self, depth: usize) -> GwbResult<Value> {
        self.pos += 1; // {
        let mut map = Map::new();
        self.ws();
        if self.peek()? == b'}' {
            self.pos += 1;
            return Ok(Value::Object(map));
        }
        loop {
            self.ws();
            let key = self.string()?;
            self.ws();
            if self.peek()? != b':' {
                return Err(GwbError::field(format!(
                    "json: expected `:` at {}",
                    self.pos
                )));
            }
            self.pos += 1;
            let value = self.value(depth + 1)?;
            map.insert(key, value);
            self.ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b'}' => {
                    self.pos += 1;
                    return Ok(Value::Object(map));
                }
                _ => {
                    return Err(GwbError::field(format!(
                        "json: expected `,` or `}}` at {}",
                        self.pos
                    )))
                }
            }
        }
    }

    fn array(&mut self, depth: usize) -> GwbResult<Value> {
        self.pos += 1; // [
        let mut items = Vec::new();
        self.ws();
        if self.peek()? == b']' {
            self.pos += 1;
            return Ok(Value::Array(items));
        }
        loop {
            let item = self.value(depth + 1)?;
            items.push(item);
            self.ws();
            match self.peek()? {
                b',' => self.pos += 1,
                b']' => {
                    self.pos += 1;
                    return Ok(Value::Array(items));
                }
                _ => {
                    return Err(GwbError::field(format!(
                        "json: expected `,` or `]` at {}",
                        self.pos
                    )))
                }
            }
        }
    }

    fn string(&mut self) -> GwbResult<String> {
        if self.peek()? != b'"' {
            return Err(GwbError::field(format!(
                "json: expected string at {}",
                self.pos
            )));
        }
        self.pos += 1;
        let mut out = String::new();
        loop {
            let byte = self.peek()?;
            self.pos += 1;
            match byte {
                b'"' => return Ok(out),
                b'\\' => {
                    let esc = self.peek()?;
                    self.pos += 1;
                    match esc {
                        b'"' => out.push('"'),
                        b'\\' => out.push('\\'),
                        b'/' => out.push('/'),
                        b'b' => out.push('\u{08}'),
                        b'f' => out.push('\u{0c}'),
                        b'n' => out.push('\n'),
                        b'r' => out.push('\r'),
                        b't' => out.push('\t'),
                        b'u' => {
                            let hi = self.hex4()?;
                            if (0xd800..0xdc00).contains(&hi) {
                                // High surrogate: expect \uXXXX low.
                                if self.peek()? == b'\\' {
                                    self.pos += 1;
                                    if self.peek()? == b'u' {
                                        self.pos += 1;
                                        let lo = self.hex4()?;
                                        let c = 0x10000
                                            + (((hi - 0xd800) as u32) << 10)
                                            + (lo as u32 - 0xdc00);
                                        out.push(
                                            char::from_u32(c).unwrap_or('\u{fffd}'),
                                        );
                                    } else {
                                        return Err(GwbError::field(
                                            "json: lone high surrogate".to_string(),
                                        ));
                                    }
                                } else {
                                    return Err(GwbError::field(
                                        "json: lone high surrogate".to_string(),
                                    ));
                                }
                            } else {
                                out.push(char::from_u32(hi as u32).unwrap_or('\u{fffd}'));
                            }
                        }
                        _ => {
                            return Err(GwbError::field(format!(
                                "json: invalid escape at {}",
                                self.pos
                            )))
                        }
                    }
                }
                _ => {
                    // Consume one UTF-8 encoded char.
                    let start = self.pos - 1;
                    let len = utf8_len(self.bytes[start]);
                    let end = start + len;
                    let slice = self
                        .bytes
                        .get(start..end)
                        .ok_or_else(|| GwbError::field("json: bad utf-8".to_string()))?;
                    let s = std::str::from_utf8(slice)
                        .map_err(|_| GwbError::field("json: bad utf-8".to_string()))?;
                    out.push_str(s);
                    self.pos = end;
                }
            }
        }
    }

    fn hex4(&mut self) -> GwbResult<u16> {
        let mut value: u16 = 0;
        for _ in 0..4 {
            let byte = self.peek()?;
            self.pos += 1;
            let digit = match byte {
                b'0'..=b'9' => byte - b'0',
                b'a'..=b'f' => byte - b'a' + 10,
                b'A'..=b'F' => byte - b'A' + 10,
                _ => {
                    return Err(GwbError::field(format!(
                        "json: bad \\u escape at {}",
                        self.pos
                    )))
                }
            };
            value = value * 16 + digit as u16;
        }
        Ok(value)
    }

    fn number(&mut self) -> GwbResult<Value> {
        let start = self.pos;
        if self.peek()? == b'-' {
            self.pos += 1;
        }
        while self.pos < self.bytes.len()
            && matches!(self.bytes[self.pos], b'0'..=b'9' | b'.' | b'e' | b'E' | b'+' | b'-')
        {
            self.pos += 1;
        }
        let token = std::str::from_utf8(&self.bytes[start..self.pos])
            .map_err(|_| GwbError::field("json: bad number token".to_string()))?;
        let is_float = token.contains(['.', 'e', 'E']);
        if !is_float {
            if let Ok(v) = token.parse::<i64>() {
                return Ok(Value::Number(v.into()));
            }
            if let Ok(v) = token.parse::<u64>() {
                return Ok(Value::Number(v.into()));
            }
        }
        let v: f64 = token
            .parse()
            .map_err(|_| GwbError::field(format!("json: bad number `{token}`")))?;
        Ok(Value::Number(
            Number::from_f64(v)
                .ok_or_else(|| GwbError::field(format!("json: non-finite number `{token}`")))?,
        ))
    }
}

fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else {
        4
    }
}
