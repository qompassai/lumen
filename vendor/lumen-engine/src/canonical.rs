//! Canonical JSON serialization for the clip format (M1).
//!
//! Independent implementation of the canonical byte form the
//! format specification defines: object keys in alphabetical
//! order, compact separators, `/` escaped as `\/` alongside the
//! standard control-character escapes, and floats printed with
//! C `%.18g` semantics (with `.0` appended when the result has
//! neither a decimal point nor an exponent, so `1.0` never
//! collapses to `1`). The freeze hash covers exactly these
//! bytes, so this writer is decided in exactly one place.

use serde_json::Value;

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
            // Sort explicitly at write time: map iteration order
            // is not a contract this writer may rely on.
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
            if digits.len() > int_len {
                body.push_str(&digits[..int_len]);
                body.push('.');
                body.push_str(&digits[int_len..]);
            } else {
                body.push_str(&digits);
                for _ in digits.len()..int_len {
                    body.push('0');
                }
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
    if !body.contains('.') && !body.contains('e') {
        body.push_str(".0");
    }
    if value < 0.0 {
        format!("-{body}")
    } else {
        body
    }
}

/// Lowercase hex SHA-256 of `bytes`.
pub fn sha256_hex(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let digest = Sha256::digest(bytes);
    let mut hex = String::with_capacity(64);
    for byte in digest {
        hex.push_str(&format!("{byte:02x}"));
    }
    hex
}

#[cfg(test)]
mod tests {
    use super::{fmt_f64, to_canonical_json};
    use serde_json::json;

    #[test]
    fn float_formatting_matches_c_g18() {
        assert_eq!(fmt_f64(0.3), "0.299999999999999989");
        assert_eq!(fmt_f64(1.0 / 3.0), "0.333333333333333315");
        assert_eq!(fmt_f64(1e20), "1e+20");
        assert_eq!(fmt_f64(100.0), "100.0");
        assert_eq!(fmt_f64(-0.0), "-0.0");
        assert_eq!(fmt_f64(0.0), "0.0");
        assert_eq!(fmt_f64(-2.5), "-2.5");
        assert_eq!(fmt_f64(1e17), "100000000000000000.0");
        assert_eq!(fmt_f64(0.15), "0.149999999999999994");
    }

    #[test]
    fn writer_sorts_keys_compacts_and_escapes_slashes() {
        let doc = json!({"b": 1, "a": "x/y", "c": [true, null, 2.5]});
        assert_eq!(
            to_canonical_json(&doc),
            "{\"a\":\"x\\/y\",\"b\":1,\"c\":[true,null,2.5]}"
        );
    }

    #[test]
    fn writer_distinguishes_integers_from_floats() {
        let doc = json!({"f": 1.0, "i": 1, "u": 18446744073709551615u64});
        assert_eq!(
            to_canonical_json(&doc),
            "{\"f\":1.0,\"i\":1,\"u\":18446744073709551615}"
        );
    }
}
