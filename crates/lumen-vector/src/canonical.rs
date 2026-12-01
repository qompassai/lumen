//! Canonical JSON serialization for the vector level format.
//!
//! The canonical byte form is the estate's standing one (the
//! same rules `lumen-engine`'s canonical writer implements for
//! the clip format): object keys in alphabetical order, compact
//! separators, `/` escaped as `\/` alongside the standard
//! control-character escapes, and floats printed with C
//! `%.18g` semantics (with `.0` appended when the result has
//! neither a decimal point nor an exponent). The document hash
//! covers exactly these bytes. This module is an independent
//! implementation of that byte form so this crate stays
//! self-contained: neither engine is a dependency of the other,
//! and this crate is a dependency of neither engine's core.

use serde_json::Value;
use sha2::{Digest, Sha256};

/// Lowercase hex SHA-256 of a byte string.
pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    format!("{:x}", hasher.finalize())
}

/// Serializes a value in the canonical byte form.
pub fn to_canonical_json(value: &Value) -> String {
    let mut out = String::new();
    write_value(value, &mut out);
    out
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
                out.push_str(&fmt_f64(v));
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
                    out.push(',');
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
            '/' => out.push_str("\\/"),
            '\u{0008}' => out.push_str("\\b"),
            '\u{000C}' => out.push_str("\\f"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            ch if (ch as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", ch as u32));
            }
            ch => out.push(ch),
        }
    }
    out.push('"');
}

/// Formats an f64 as C `printf("%.18g")` does, then appends
/// `.0` when the result has no `.` and no exponent marker.
pub fn fmt_f64(value: f64) -> String {
    if value.is_nan() {
        return "nan".to_string();
    }
    if value.is_infinite() {
        return if value < 0.0 { "-inf" } else { "inf" }.to_string();
    }
    if value == 0.0 {
        return if value.is_sign_negative() {
            "-0.0".to_string()
        } else {
            "0.0".to_string()
        };
    }
    // 18 significant digits, correctly rounded: Rust's
    // exponential formatting with 17 fraction digits produces
    // exactly the %.18g digit sequence.
    let scientific = format!("{:.17e}", value.abs());
    let (mantissa, exponent_text) = scientific
        .split_once('e')
        .expect("exponential format always carries an exponent");
    let exponent: i32 = exponent_text
        .parse()
        .expect("exponential exponent is an integer");
    let mut digits: String = mantissa.chars().filter(|c| *c != '.').collect();
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    let mut body = String::new();
    if (-4..18).contains(&exponent) {
        if exponent >= 0 {
            let int_len = (exponent + 1) as usize;
            if digits.len() <= int_len {
                body.push_str(&digits);
                for _ in digits.len()..int_len {
                    body.push('0');
                }
            } else {
                body.push_str(&digits[..int_len]);
                body.push('.');
                body.push_str(&digits[int_len..]);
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
        if exponent < 0 {
            body.push('-');
        } else {
            body.push('+');
        }
        body.push_str(&format!("{:02}", exponent.abs()));
    }
    if !body.contains('.') && !body.contains('e') {
        body.push_str(".0");
    }
    if value < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}
