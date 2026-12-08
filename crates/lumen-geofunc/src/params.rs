//! The parameter mechanism (DESIGN section 7): a faithful Rust port of
//! the publisher's `cas_demo/params.py` — one implementation for both the
//! code surface (the probe CLI) and the hand surface (a later tranche's
//! panel), so the two can never drift.
//!
//! Discovery is the validator's census (section 5.4): a top-level
//! assignment whose value is a numeric literal (a unary minus allowed) or
//! a tuple/list of at most 4 numeric literals. Spans are UTF-8 byte
//! offsets into the programme text, the leading minus included, exactly
//! as the publisher's `ast`-based spans. Rewrites splice new literals
//! into the recorded spans back-to-front, format with [`fmt_number`],
//! and re-parse; a rewrite that does not parse is an error, never a
//! written file.

use serde::Serialize;
use tree_sitter::Node;

use crate::program::Program;

/// The publisher's slider cap: the surfaced set is the first 12
/// parameters; the census itself is uncapped.
pub const MAX_SLIDERS: usize = 12;

/// One discovered parameter (the publisher's `Param` dataclass).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Param {
    /// `RADIUS`, or `SIZE[1]` for a tuple/list element.
    pub key: String,
    pub value: f64,
    pub is_int: bool,
    /// Byte span of the literal (a leading minus included), UTF-8 offsets.
    pub start: usize,
    pub end: usize,
    pub minimum: f64,
    pub maximum: f64,
    pub step: f64,
    /// 1-based line of the assignment.
    pub line: usize,
}

/// The value of a numeric literal node: `(value, is_int)` for an integer
/// or float literal, a unary +/- over one, else None. Mirrors the
/// publisher's `_num`.
fn num_value(program: &Program, node: Node) -> Option<(f64, bool)> {
    match node.kind() {
        "integer" => parse_int_literal(program.text(node)).map(|v| (v, true)),
        "float" => parse_float_literal(program.text(node)).map(|v| (v, false)),
        "unary_operator" => {
            let op = node.child_by_field_name("operator")?;
            let arg = node.child_by_field_name("argument")?;
            let (v, is_int) = num_value(program, arg)?;
            match program.text(op) {
                "-" => Some((-v, is_int)),
                "+" => Some((v, is_int)),
                _ => None,
            }
        }
        _ => None,
    }
}

/// Parse a Python integer literal (decimal, 0x, 0o, 0b; underscores
/// allowed) to f64, as Python's `float(int)` conversion of the literal.
fn parse_int_literal(text: &str) -> Option<f64> {
    let t: String = text.chars().filter(|&c| c != '_').collect();
    let (digits, base) = if let Some(rest) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        (rest, 16.0)
    } else if let Some(rest) = t.strip_prefix("0o").or_else(|| t.strip_prefix("0O")) {
        (rest, 8.0)
    } else if let Some(rest) = t.strip_prefix("0b").or_else(|| t.strip_prefix("0B")) {
        (rest, 2.0)
    } else {
        (t.as_str(), 10.0)
    };
    if digits.is_empty() {
        return None;
    }
    let mut v = 0.0_f64;
    for c in digits.chars() {
        let d = c.to_digit(16)? as f64;
        if d >= base {
            return None;
        }
        v = v * base + d;
    }
    Some(v)
}

/// Parse a Python float literal (decimal, optional exponent; underscores
/// allowed) to f64.
fn parse_float_literal(text: &str) -> Option<f64> {
    let t: String = text.chars().filter(|&c| c != '_').collect();
    t.parse::<f64>().ok()
}

/// The publisher's `_nice_step`: a 1/2/5-grid step at or above `x`.
fn nice_step(x: f64) -> f64 {
    if x <= 0.0 {
        return 0.001;
    }
    let e = x.log10().floor();
    for m in [1.0, 2.0, 5.0, 10.0] {
        if m * 10.0_f64.powf(e) >= x {
            return (m * 10.0_f64.powf(e)).max(1e-4);
        }
    }
    10.0_f64.powf(e + 1.0).max(1e-4)
}

/// The publisher's `_range`: inferred (minimum, maximum, step) for a
/// parameter value. A hand-surface convenience, named as heuristic in
/// DESIGN section 7; the code surface accepts any literal, range-free.
fn range_of(v: f64, is_int: bool) -> (f64, f64, f64) {
    if is_int {
        if v > 0.0 {
            ((v / 4.0).floor().max(1.0), (2.0 * v).max(v + 4.0), 1.0)
        } else if v < 0.0 {
            ((2.0 * v).min(v - 4.0), 0.0, 1.0)
        } else {
            (0.0, 8.0, 1.0)
        }
    } else if v > 0.0 {
        (0.0, 2.0 * v, nice_step(v / 50.0))
    } else if v < 0.0 {
        (2.0 * v, 0.0, nice_step(-v / 50.0))
    } else {
        (-0.5, 0.5, 0.01)
    }
}

/// Discover parameters in programme text: `(params, n_more)` — the first
/// `limit` candidates in programme order and how many were left out.
/// Mirrors `find_params`; a text that does not parse yields no parameters.
pub fn find_params(code: &str, limit: usize) -> (Vec<Param>, usize) {
    let program = Program::parse(code);
    if program.has_error() {
        return (Vec::new(), 0);
    }
    let mut out: Vec<Param> = Vec::new();
    for stmt in program.statements(program.root()) {
        if stmt.kind() != "assignment" {
            continue;
        }
        // An annotated assignment is an AnnAssign to Python's ast, which
        // the discovery rule does not admit.
        if stmt.child_by_field_name("type").is_some() {
            continue;
        }
        let (Some(left), Some(right)) = (
            stmt.child_by_field_name("left"),
            stmt.child_by_field_name("right"),
        ) else {
            continue;
        };
        if left.kind() != "identifier" {
            continue;
        }
        let name = program.text(left);
        let line = stmt.start_position().row + 1;
        let mut elems: Vec<(String, Node, (f64, bool))> = Vec::new();
        if let Some(one) = num_value(&program, right) {
            elems.push((name.to_string(), right, one));
        } else if right.kind() == "tuple" || right.kind() == "list" {
            let items = program.children(right);
            if !items.is_empty() && items.len() <= 4 {
                let mut all = Vec::new();
                let mut ok = true;
                for (i, item) in items.iter().enumerate() {
                    match num_value(&program, *item) {
                        Some(v) => all.push((format!("{name}[{i}]"), *item, v)),
                        None => {
                            ok = false;
                            break;
                        }
                    }
                }
                if ok {
                    elems = all;
                }
            }
        }
        for (key, node, (v, is_int)) in elems {
            let (minimum, maximum, step) = range_of(v, is_int);
            out.push(Param {
                key,
                value: v,
                is_int,
                start: node.start_byte(),
                end: node.end_byte(),
                minimum,
                maximum,
                step,
                line,
            });
        }
    }
    let n_more = out.len().saturating_sub(limit);
    out.truncate(limit);
    (out, n_more)
}

/// The corpus's number style (the publisher's `fmt_number`): integers as
/// integers; floats with at most 4 decimals, trailing zeros stripped, no
/// leading zero (`.5`, `-.25`); negative zero prints `0.0`.
pub fn fmt_number(v: f64, is_int: bool) -> String {
    if is_int {
        return format!("{:.0}", v.round_ties_even());
    }
    let mut s = format!("{v:.4}");
    if s.contains('.') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.push('0');
        }
    }
    if s == "-0.0" || s == "-0" {
        s = "0.0".to_string();
    }
    if s.starts_with("0.") && s != "0.0" {
        s.remove(0);
    } else if let Some(rest) = s.strip_prefix("-0") {
        // Python: "-" + s[2..] — the dot stays, the zero goes.
        s = format!("-{rest}");
    }
    s
}

/// The text with each parameter's literal replaced by its new value
/// (spans replaced from the end backwards; a `None` value leaves the
/// literal untouched). The result is re-parsed; a rewrite that does not
/// parse is an error. Mirrors `apply_params`.
pub fn apply_params(code: &str, params: &[Param], values: &[Option<f64>]) -> Result<String, String> {
    let mut pairs: Vec<(&Param, Option<f64>)> = params.iter().zip(values.iter().copied()).collect();
    pairs.sort_by_key(|(p, _)| std::cmp::Reverse(p.start));
    let mut b = code.as_bytes().to_vec();
    for (p, v) in pairs {
        let Some(v) = v else { continue };
        let text = fmt_number(v, p.is_int);
        b.splice(p.start..p.end, text.bytes());
    }
    let new = String::from_utf8(b).map_err(|e| format!("rewrite is not valid UTF-8: {e}"))?;
    if Program::parse(&new).has_error() {
        return Err("rewrite does not parse".to_string());
    }
    Ok(new)
}

/// True when `code` differs from `original` at most in the literals of
/// its named constants — the masked-diff check (the publisher's
/// `only_constants_changed`), the mechanical definition of a slider-only
/// edit.
pub fn only_constants_changed(original: &str, code: &str) -> bool {
    if original == code {
        return true;
    }
    let (a, _) = find_params(original, 10_000);
    let (b, _) = find_params(code, 10_000);
    if a.iter().map(|p| &p.key).collect::<Vec<_>>() != b.iter().map(|p| &p.key).collect::<Vec<_>>() {
        return false;
    }
    fn masked(text: &str, ps: &[Param]) -> Vec<u8> {
        let mut raw = text.as_bytes().to_vec();
        let mut spans: Vec<&Param> = ps.iter().collect();
        spans.sort_by_key(|p| std::cmp::Reverse(p.start));
        for p in spans {
            raw.splice(p.start..p.end, [0_u8]);
        }
        raw
    }
    masked(original, &a) == masked(code, &b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fmt_number_corpus_style() {
        assert_eq!(fmt_number(0.5, false), ".5");
        assert_eq!(fmt_number(-0.25, false), "-.25");
        assert_eq!(fmt_number(0.0, false), "0.0");
        assert_eq!(fmt_number(-0.0, false), "0.0");
        assert_eq!(fmt_number(2.0, false), "2.0");
        assert_eq!(fmt_number(0.1133, false), ".1133");
        assert_eq!(fmt_number(3.0, true), "3");
        assert_eq!(fmt_number(2.5, true), "2"); // Python round(): half to even
    }

    #[test]
    fn find_and_apply_round_trip() {
        let code = "RADIUS = .5\nSIZE = (.4, .3, .1)\n\ndef geometry():\n    return gf.sphere(RADIUS)\n";
        let (params, more) = find_params(code, MAX_SLIDERS);
        assert_eq!(more, 0);
        assert_eq!(params.len(), 4);
        assert_eq!(params[0].key, "RADIUS");
        assert_eq!(params[1].key, "SIZE[0]");
        let same = apply_params(code, &params, &[None, None, None, None]).unwrap();
        assert_eq!(same, code);
        let changed = apply_params(code, &params, &[Some(0.75), None, None, None]).unwrap();
        assert!(changed.contains("RADIUS = .75"));
        assert!(only_constants_changed(code, &changed));
    }
}
