//! lumen-battle — the `battle/1` shared-core battle spec, bundled by
//! lumen as a self-contained artefact (Owner ruling 2026-12-07,
//! F-SM-1: the battle family is an SFW mechanism extract; F-SM-3: one
//! shared-core spec, versioned once, bundled by both engines).
//!
//! This crate is lumen's own copy. It is not a dependency on torogao
//! and torogao is not a dependency of it: each engine bundles the
//! version it consumes, and neither engine's bundle is a runtime
//! dependency of the other (independence ruling, 2026-12-01). No
//! path in this artefact points outside lumen's tree.
//!
//! The semantics of record are `crates/lumen-battle/SPEC.md`
//! (battle/1, version 1.0). This implementation is a line-for-line
//! port of the spec's stdlib-only Python reference implementation
//! (`reference/battle.py` in the spec tree of record): canonical
//! parser/serialiser, one validator per table shape, cross-table
//! validators (combo→skill, elite→buff), the stat/buff algebra
//! evaluators, the judge, and the deterministic frame sim. Every
//! refusal is a named code (SPEC §11); there is no silent clamp,
//! default, or fallback. The clamps in the algebra are stated rules
//! of the mechanism, applied identically by every consumer.
//!
//! Bloch discipline: mechanism only. The conformance fixtures under
//! `crates/lumen-battle/tests/fixtures/` are the spec's synthetic
//! fixtures, copied byte-identically; no value, name, or example
//! from any source title appears in this crate.

use serde_json::{Map, Value};
use std::collections::{HashMap, HashSet};
use std::fmt;

pub const FORMAT: &str = "battle/1";

/// A named refusal: every rejection in battle/1 carries one of the
/// codes listed in SPEC §11.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub code: String,
    pub detail: String,
}

impl Refusal {
    pub fn new(code: &str, detail: impl Into<String>) -> Self {
        Refusal {
            code: code.to_string(),
            detail: detail.into(),
        }
    }
}

impl fmt::Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.detail.is_empty() {
            write!(f, "{}", self.code)
        } else {
            write!(f, "{}: {}", self.code, self.detail)
        }
    }
}

impl std::error::Error for Refusal {}

pub type Result<T> = std::result::Result<T, Refusal>;

// ------------------------------------------------------------ canonical form
/// Canonical serialisation: JSON, keys sorted lexicographically at
/// every depth, separators `(",", ":")`, UTF-8, exactly one trailing
/// newline. The writer sorts object keys itself, so the output does
/// not depend on the map representation serde_json was built with.
pub fn canonical_bytes(v: &Value) -> Vec<u8> {
    let mut s = String::new();
    write_value(v, &mut s);
    s.push('\n');
    s.into_bytes()
}

fn write_value(v: &Value, out: &mut String) {
    match v {
        Value::Null => out.push_str("null"),
        Value::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                out.push_str(&i.to_string());
            } else if let Some(u) = n.as_u64() {
                out.push_str(&u.to_string());
            } else {
                // Unreachable for a tree that passed `parse` (floats
                // are refused there); kept total, never silent.
                out.push_str(&n.to_string());
            }
        }
        Value::String(s) => {
            out.push_str(&serde_json::to_string(s).expect("string serialisation is infallible"));
        }
        Value::Array(a) => {
            out.push('[');
            for (i, e) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                write_value(e, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            let mut keys: Vec<&String> = m.keys().collect();
            keys.sort();
            out.push('{');
            for (i, k) in keys.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                out.push_str(
                    &serde_json::to_string(k).expect("string serialisation is infallible"),
                );
                out.push(':');
                write_value(&m[*k], out);
            }
            out.push('}');
        }
    }
}

fn refuse_non_integers(v: &Value) -> Result<()> {
    match v {
        Value::Number(n) => {
            if n.as_i64().is_none() {
                return Err(Refusal::new(
                    "E_NON_INTEGER",
                    "battle/1 artefacts carry integers only",
                ));
            }
            Ok(())
        }
        Value::Array(a) => {
            for e in a {
                refuse_non_integers(e)?;
            }
            Ok(())
        }
        Value::Object(m) => {
            for e in m.values() {
                refuse_non_integers(e)?;
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

/// Parse bytes → value. Refuses non-canonical input so that
/// round-trip byte-identity is a property of the parser, not luck.
/// (Unparseable input — invalid UTF-8 or invalid JSON — is refused
/// `E_NON_CANONICAL`: it cannot be in canonical form.)
pub fn parse(data: &[u8]) -> Result<Value> {
    let text = std::str::from_utf8(data)
        .map_err(|_| Refusal::new("E_NON_CANONICAL", "input is not UTF-8"))?;
    let obj: Value = serde_json::from_str(text)
        .map_err(|_| Refusal::new("E_NON_CANONICAL", "input is not valid JSON"))?;
    refuse_non_integers(&obj)?;
    if canonical_bytes(&obj) != data {
        return Err(Refusal::new(
            "E_NON_CANONICAL",
            "input is not in canonical form",
        ));
    }
    Ok(obj)
}

// ------------------------------------------------------------ shared helpers
fn int(v: Option<&Value>, code: &str, field: &str) -> Result<i64> {
    match v {
        Some(Value::Number(n)) => n
            .as_i64()
            .ok_or_else(|| Refusal::new(code, format!("{field} must be an integer"))),
        _ => Err(Refusal::new(code, format!("{field} must be an integer"))),
    }
}

/// Floor division (the spec's division is floor division
/// throughout); `b` is positive at every call site.
fn fdiv(a: i128, b: i128) -> i128 {
    let q = a / b;
    if a % b != 0 && ((a < 0) != (b < 0)) {
        q - 1
    } else {
        q
    }
}

fn get_i64(obj: &Value, key: &str) -> i64 {
    obj.get(key).and_then(Value::as_i64).unwrap_or(0)
}

fn check_header(t: &Value, kind: &str) -> Result<()> {
    if !t.is_object() || t.get("format").and_then(Value::as_str) != Some(FORMAT) {
        return Err(Refusal::new("E_FORMAT", "missing or wrong format name"));
    }
    if t.get("kind").and_then(Value::as_str) != Some(kind) {
        return Err(Refusal::new("E_KIND", format!("expected kind {kind}")));
    }
    if !matches!(t.get("rows"), Some(Value::Array(_))) {
        return Err(Refusal::new("E_SHAPE", "rows must be a list"));
    }
    Ok(())
}

fn rows(t: &Value) -> &Vec<Value> {
    t.get("rows")
        .and_then(Value::as_array)
        .expect("check_header guarantees rows is a list")
}

fn ids(t: &Value) -> Result<HashSet<String>> {
    let mut seen = HashSet::new();
    for r in rows(t) {
        let id = r.get("id").and_then(Value::as_str).unwrap_or("");
        if id.is_empty() {
            return Err(Refusal::new("E_SHAPE", "row id must be a non-empty string"));
        }
        if !seen.insert(id.to_string()) {
            return Err(Refusal::new("E_DUPLICATE_ID", id));
        }
    }
    Ok(seen)
}

fn obj_of(pairs: Vec<(&str, Value)>) -> Value {
    let mut m = Map::new();
    for (k, v) in pairs {
        m.insert(k.to_string(), v);
    }
    Value::Object(m)
}

fn res_map(hp: i64, sp: i64, discipline: i64) -> Value {
    obj_of(vec![
        ("hp", Value::from(hp)),
        ("sp", Value::from(sp)),
        ("discipline", Value::from(discipline)),
    ])
}

const RESOURCES: [&str; 3] = ["hp", "sp", "discipline"];

// ---------------------------------------------------------------- difficulty
pub fn validate_difficulty(t: &Value) -> Result<Value> {
    check_header(t, "difficulty")?;
    ids(t)?;
    for r in rows(t) {
        let id = r.get("id").and_then(Value::as_str).unwrap_or("");
        let f = r.get("fixes");
        if !matches!(f, Some(Value::Object(_))) {
            return Err(Refusal::new("E_SHAPE", "fixes must be an object"));
        }
        let f = f.expect("checked above");
        for k in ["hp_milli", "damage_milli", "attack_rate_milli"] {
            let v = int(f.get(k), "E_NON_INTEGER", k)?;
            if v <= 0 {
                return Err(Refusal::new("E_FIX_NONPOSITIVE", format!("{id}.{k}")));
            }
        }
        // The fixes must multiply out to the declared combined value:
        // combined_milli = floor(hp * damage * rate / 1_000_000).
        let product = fdiv(
            i128::from(get_i64(f, "hp_milli"))
                * i128::from(get_i64(f, "damage_milli"))
                * i128::from(get_i64(f, "attack_rate_milli")),
            1_000_000,
        );
        let declared = int(r.get("combined_milli"), "E_NON_INTEGER", "combined_milli")?;
        if i128::from(declared) != product {
            return Err(Refusal::new(
                "E_FIX_PRODUCT_MISMATCH",
                format!("{id} declares {declared}, fixes multiply out to {product}"),
            ));
        }
    }
    Ok(t.clone())
}

pub fn apply_difficulty(base: &Value, row: &Value) -> Value {
    let f = row.get("fixes").expect("validated row carries fixes");
    let apply = |stat: &str, fix_key: &str| -> i64 {
        i64::try_from(fdiv(
            i128::from(get_i64(base, stat)) * i128::from(get_i64(f, fix_key)),
            1000,
        ))
        .expect("difficulty application stays in i64 range")
    };
    res_map_named(
        apply("hp", "hp_milli"),
        apply("damage", "damage_milli"),
        apply("attack_rate", "attack_rate_milli"),
    )
}

fn res_map_named(hp: i64, damage: i64, attack_rate: i64) -> Value {
    obj_of(vec![
        ("hp", Value::from(hp)),
        ("damage", Value::from(damage)),
        ("attack_rate", Value::from(attack_rate)),
    ])
}

// ---------------------------------------------------------------- skills
pub const COST_TYPES: [&str; 3] = ["sp", "hp", "none"];

pub fn validate_skills(t: &Value) -> Result<Value> {
    check_header(t, "skill")?;
    ids(t)?;
    for r in rows(t) {
        let id = r.get("id").and_then(Value::as_str).unwrap_or("");
        if !COST_TYPES.contains(&r.get("cost_type").and_then(Value::as_str).unwrap_or("")) {
            return Err(Refusal::new("E_SKILL_COST_TYPE", id));
        }
        for k in [
            "cost_amount",
            "cast_time_ticks",
            "need_time_ticks",
            "cooldown_ticks",
            "range",
        ] {
            let v = int(r.get(k), "E_NON_INTEGER", k)?;
            if v < 0 {
                return Err(Refusal::new("E_SKILL_NEGATIVE_FIELD", format!("{id}.{k}")));
            }
        }
        if r.get("cost_type").and_then(Value::as_str) == Some("none")
            && get_i64(r, "cost_amount") != 0
        {
            return Err(Refusal::new(
                "E_SKILL_COST_TYPE",
                format!("{id}: none cost with amount"),
            ));
        }
    }
    Ok(t.clone())
}

// ---------------------------------------------------------------- combos
pub fn validate_combos(t: &Value, skill_ids: &HashSet<String>) -> Result<Value> {
    check_header(t, "combo")?;
    ids(t)?;
    for r in rows(t) {
        let id = r.get("id").and_then(Value::as_str).unwrap_or("");
        let steps = r.get("steps").and_then(Value::as_array);
        let steps = match steps {
            Some(s) if !s.is_empty() => s,
            _ => return Err(Refusal::new("E_COMBO_EMPTY", id)),
        };
        let mut prev_end: i64 = -1;
        for s in steps {
            let sid = s.get("skill_id").and_then(Value::as_str).unwrap_or("");
            if !skill_ids.contains(sid) {
                return Err(Refusal::new("E_COMBO_UNKNOWN_SKILL", sid));
            }
            let a = int(
                s.get("window_start_tick"),
                "E_NON_INTEGER",
                "window_start_tick",
            )?;
            let b = int(s.get("window_end_tick"), "E_NON_INTEGER", "window_end_tick")?;
            if a < 0 || b <= a {
                return Err(Refusal::new("E_COMBO_WINDOW", id));
            }
            if a <= prev_end {
                return Err(Refusal::new("E_COMBO_WINDOW_ORDER", id));
            }
            prev_end = b;
        }
    }
    Ok(t.clone())
}

// ---------------------------------------------------------------- buffs (M-28)
pub const TIMEPOINTS: [&str; 6] = [
    "on_apply",
    "begin_turn",
    "end_turn",
    "on_hit",
    "on_suffer",
    "never",
];

pub fn validate_buffs(t: &Value) -> Result<Value> {
    check_header(t, "buff")?;
    let all_ids = ids(t)?;
    let mut series_max: HashMap<String, i64> = HashMap::new();
    for r in rows(t) {
        let id = r.get("id").and_then(Value::as_str).unwrap_or("");
        let ms = int(r.get("max_stack"), "E_NON_INTEGER", "max_stack")?;
        if ms < 1 {
            return Err(Refusal::new("E_BUFF_MAX_STACK", id));
        }
        let sid = r.get("series_id").and_then(Value::as_str).unwrap_or("");
        if sid.is_empty() {
            return Err(Refusal::new("E_SHAPE", "series_id required"));
        }
        if let Some(prev) = series_max.get(sid)
            && *prev != ms
        {
            return Err(Refusal::new("E_BUFF_SERIES_MAX_CONFLICT", sid));
        }
        series_max.insert(sid.to_string(), ms);
        for k in ["trigger_timepoint", "tick_timepoint"] {
            if !TIMEPOINTS.contains(&r.get(k).and_then(Value::as_str).unwrap_or("")) {
                return Err(Refusal::new("E_BUFF_TIMEPOINT", format!("{id}.{k}")));
            }
        }
        for k in ["required_buff_id", "blocked_buff_id"] {
            if let Some(v) = r.get(k)
                && !v.is_null()
            {
                let v = v.as_str().unwrap_or("");
                if !all_ids.contains(v) {
                    return Err(Refusal::new("E_BUFF_GATE_UNKNOWN", format!("{id}.{k}")));
                }
            }
        }
        let req = r.get("required_buff_id");
        if matches!(req, Some(v) if !v.is_null()) && req == r.get("blocked_buff_id") {
            return Err(Refusal::new("E_BUFF_GATE_CONTRADICTION", id));
        }
        let per = r.get("per_stack");
        let per = match per {
            Some(Value::Object(m)) => m,
            _ => return Err(Refusal::new("E_SHAPE", "per_stack required")),
        };
        for (k, v) in per {
            int(Some(v), "E_NON_INTEGER", &format!("per_stack.{k}"))?;
        }
        if let Some(ab) = r.get("absorb")
            && !ab.is_null()
        {
            let ab = match ab {
                Value::Object(m) => m,
                _ => return Err(Refusal::new("E_SHAPE", "absorb must be an object")),
            };
            for (_user, d) in ab {
                let d = match d {
                    Value::Object(m) => m,
                    _ => return Err(Refusal::new("E_SHAPE", "absorb entry must be an object")),
                };
                for (res, pct) in d {
                    if !RESOURCES.contains(&res.as_str()) {
                        return Err(Refusal::new("E_BUFF_ABSORB_RESOURCE", res.clone()));
                    }
                    let pct = int(Some(pct), "E_NON_INTEGER", "absorb percent")?;
                    if !(0..=100).contains(&pct) {
                        return Err(Refusal::new("E_BUFF_ABSORB_RANGE", res.clone()));
                    }
                }
            }
        }
    }
    Ok(t.clone())
}

/// BuffSum × stack: every numeric per-stack field multiplied by the
/// stack count; absorb dictionaries summed per user per resource.
/// Refuses a stack above the series max-stack.
pub fn buff_sum(buff_row: &Value, stack: i64) -> Result<Value> {
    if stack < 0 {
        return Err(Refusal::new("E_BUFF_STACK_RANGE", "stack"));
    }
    let max_stack = get_i64(buff_row, "max_stack");
    if stack > max_stack {
        let id = buff_row.get("id").and_then(Value::as_str).unwrap_or("");
        return Err(Refusal::new(
            "E_BUFF_STACK_EXCEEDS_SERIES_MAX",
            format!("{id} stack {stack} > max_stack {max_stack}"),
        ));
    }
    let mut per_total = Map::new();
    if let Some(Value::Object(per)) = buff_row.get("per_stack") {
        for (k, v) in per {
            let v = v.as_i64().expect("per_stack values are integers");
            per_total.insert(
                k.clone(),
                Value::from(
                    i64::try_from(i128::from(v) * i128::from(stack))
                        .expect("buff sum stays in i64 range"),
                ),
            );
        }
    }
    let mut absorb = Map::new();
    if let Some(Value::Object(ab)) = buff_row.get("absorb") {
        for (user, d) in ab {
            let mut entry = Map::new();
            if let Value::Object(d) = d {
                for (res, pct) in d {
                    let pct = pct.as_i64().expect("absorb percents are integers");
                    entry.insert(
                        res.clone(),
                        Value::from(
                            i64::try_from(i128::from(pct) * i128::from(stack))
                                .expect("absorb sum stays in i64 range"),
                        ),
                    );
                }
            }
            absorb.insert(user.clone(), Value::Object(entry));
        }
    }
    Ok(obj_of(vec![
        ("per_stack_total", Value::Object(per_total)),
        ("absorb", Value::Object(absorb)),
    ]))
}

/// Required/blocked gates: Ok(true) iff the buff may be applied.
pub fn buff_gate(buff_row: &Value, active_buff_ids: &HashSet<String>) -> Result<bool> {
    if let Some(req) = buff_row.get("required_buff_id")
        && let Some(req) = req.as_str()
        && !active_buff_ids.contains(req)
    {
        return Err(Refusal::new("E_BUFF_GATE_REQUIRED_MISSING", req));
    }
    if let Some(blk) = buff_row.get("blocked_buff_id")
        && let Some(blk) = blk.as_str()
        && active_buff_ids.contains(blk)
    {
        return Err(Refusal::new("E_BUFF_GATE_BLOCKED_PRESENT", blk));
    }
    Ok(true)
}

// ---------------------------------------------------------------- elite effects
pub fn validate_elite_effects(t: &Value, buff_ids: &HashSet<String>) -> Result<Value> {
    check_header(t, "elite_effect")?;
    ids(t)?;
    for r in rows(t) {
        let id = r.get("id").and_then(Value::as_str).unwrap_or("");
        let bid = r.get("buff_id").and_then(Value::as_str).unwrap_or("");
        if !buff_ids.contains(bid) {
            return Err(Refusal::new("E_ELITE_UNKNOWN_BUFF", bid));
        }
        let st = int(r.get("stack"), "E_NON_INTEGER", "stack")?;
        if st < 1 {
            return Err(Refusal::new("E_ELITE_STACK", id));
        }
    }
    Ok(t.clone())
}

// ---------------------------------------------------------------- stat block (M-27)
/// Total = Upgraded + Buffed, per resource.
pub fn total_percent(upgraded: &Value, buffed: &Value) -> Value {
    res_map(
        get_i64(upgraded, "hp") + get_i64(buffed, "hp"),
        get_i64(upgraded, "sp") + get_i64(buffed, "sp"),
        get_i64(upgraded, "discipline") + get_i64(buffed, "discipline"),
    )
}

/// actual max = floor(max × (1 + Total% × 0.01)), per resource.
pub fn actual_max(base_max: &Value, total_pct: &Value) -> Value {
    let one = |res: &str| -> i64 {
        i64::try_from(fdiv(
            i128::from(get_i64(base_max, res)) * i128::from(100 + get_i64(total_pct, res)),
            100,
        ))
        .expect("actual max stays in i64 range")
    };
    res_map(one("hp"), one("sp"), one("discipline"))
}

/// RULE-RESCALE-ASYMMETRY (named rule of record): when a resource's
/// total percent INCREASES, its current value scales by the delta
/// factor new_actual_max / old_actual_max (floored) — for HP and SP
/// only. The discipline current does NOT scale on increase. On
/// decrease or equality no current scales. Afterwards every current
/// is clamped to [0, actual_max].
pub fn apply_total_change(state: &Value, new_total_pct: &Value) -> Value {
    let base_max = state.get("base_max").expect("state carries base_max");
    let old_total = state
        .get("total_percent")
        .expect("state carries total_percent");
    let old_am = actual_max(base_max, old_total);
    let new_am = actual_max(base_max, new_total_pct);
    let mut cur = state
        .get("current")
        .and_then(Value::as_object)
        .expect("state carries current")
        .clone();
    for res in ["hp", "sp"] {
        // discipline deliberately absent: asymmetry
        if get_i64(new_total_pct, res) > get_i64(old_total, res) {
            let c = get_i64(state.get("current").expect("state carries current"), res);
            let scaled = if get_i64(&old_am, res) != 0 {
                i64::try_from(fdiv(
                    i128::from(c) * i128::from(get_i64(&new_am, res)),
                    i128::from(get_i64(&old_am, res)),
                ))
                .expect("rescaled current stays in i64 range")
            } else {
                c
            };
            cur.insert(res.to_string(), Value::from(scaled));
        }
    }
    for res in RESOURCES {
        let c = cur.get(res).and_then(Value::as_i64).unwrap_or(0);
        let clamped = c.max(0).min(get_i64(&new_am, res));
        cur.insert(res.to_string(), Value::from(clamped));
    }
    obj_of(vec![
        ("base_max", base_max.clone()),
        ("current", Value::Object(cur)),
        ("total_percent", new_total_pct.clone()),
        ("actual_max", new_am),
    ])
}

/// A stat-block transition case asserts an expected after-state.
/// Refused when the expectation violates the algebra — in particular
/// when the discipline current was scaled on an increase.
pub fn check_transition(case: &Value) -> Result<Value> {
    let before = case.get("before").expect("case carries before");
    let after_total = case
        .get("after_total_percent")
        .expect("case carries after_total_percent");
    let got = apply_total_change(before, after_total);
    let exp = case
        .get("expected_current")
        .expect("case carries expected_current");
    for res in RESOURCES {
        if get_i64(got.get("current").expect("result carries current"), res) != get_i64(exp, res) {
            if res == "discipline"
                && get_i64(after_total, "discipline")
                    > get_i64(
                        before
                            .get("total_percent")
                            .expect("before carries total_percent"),
                        "discipline",
                    )
            {
                return Err(Refusal::new(
                    "E_RESCALE_DISCIPLINE_SCALED",
                    "discipline current scaled on total increase",
                ));
            }
            return Err(Refusal::new("E_STAT_TRANSITION_MISMATCH", res));
        }
    }
    Ok(got)
}

/// BeginTurn recovery algebra: HP += Total.HPRecovery;
/// SP += own SPRecovery + Total.SPRecovery; discipline unchanged;
/// all currents clamped to [0, actual_max].
pub fn begin_turn_recovery(state: &Value, own_sp_recovery: i64, total_recovery: &Value) -> Value {
    let am = actual_max(
        state.get("base_max").expect("state carries base_max"),
        state
            .get("total_percent")
            .expect("state carries total_percent"),
    );
    let mut cur = state
        .get("current")
        .and_then(Value::as_object)
        .expect("state carries current")
        .clone();
    let hp = (get_i64(state.get("current").expect("state carries current"), "hp")
        + get_i64(total_recovery, "hp"))
    .max(0)
    .min(get_i64(&am, "hp"));
    cur.insert("hp".to_string(), Value::from(hp));
    let sp = (get_i64(state.get("current").expect("state carries current"), "sp")
        + own_sp_recovery
        + get_i64(total_recovery, "sp"))
    .max(0)
    .min(get_i64(&am, "sp"));
    cur.insert("sp".to_string(), Value::from(sp));
    let mut out = state.as_object().expect("state is an object").clone();
    out.insert("current".to_string(), Value::Object(cur));
    out.insert("actual_max".to_string(), am);
    Value::Object(out)
}

// ---------------------------------------------------------------- phase FSM
pub const PHASE_ORDER: [&str; 5] = ["begin_turn", "pre_handle", "handle", "judge", "end_turn"];

pub fn validate_phases(t: &Value) -> Result<Value> {
    check_header(t, "phase_fsm")?;
    if rows(t).len() != 1 {
        return Err(Refusal::new("E_SHAPE", "phase_fsm carries exactly one row"));
    }
    let r = &rows(t)[0];
    let order: Vec<&str> = r
        .get("order")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_str).collect())
        .unwrap_or_default();
    if order != PHASE_ORDER {
        return Err(Refusal::new(
            "E_PHASE_ORDER",
            format!("phase order must be {}", PHASE_ORDER.join(",")),
        ));
    }
    if r.get("judge_removal_before_verdict") != Some(&Value::Bool(true)) {
        return Err(Refusal::new(
            "E_JUDGE_ORDER",
            "judge phase must remove the dead before the verdict",
        ));
    }
    Ok(t.clone())
}

/// Judge-after-removal ordering: first remove participants with
/// hp ≤ 0, then verdict over the survivors: no player-side left →
/// `defeated`; no enemy-side left → `win`; otherwise `in_battle`.
pub fn judge(participants: &[Value]) -> Value {
    let mut removed: Vec<Value> = Vec::new();
    let mut sides: HashSet<&str> = HashSet::new();
    for p in participants {
        if get_i64(p, "hp") <= 0 {
            removed.push(Value::from(
                p.get("id").and_then(Value::as_str).unwrap_or(""),
            ));
        } else {
            sides.insert(p.get("side").and_then(Value::as_str).unwrap_or(""));
        }
    }
    let verdict = if !sides.contains("player") {
        "defeated"
    } else if !sides.contains("enemy") {
        "win"
    } else {
        "in_battle"
    };
    obj_of(vec![
        ("removed", Value::Array(removed)),
        ("verdict", Value::from(verdict)),
    ])
}

// ---------------------------------------------------------------- frame rows + sim (M-39)
pub fn validate_frame_rows(t: &Value) -> Result<Value> {
    check_header(t, "frame_row")?;
    ids(t)?;
    for r in rows(t) {
        let id = r.get("id").and_then(Value::as_str).unwrap_or("");
        for k in [
            "damage",
            "hit_stun_frames",
            "invincibility_frames",
            "knockback_milli",
        ] {
            let v = int(r.get(k), "E_NON_INTEGER", k)?;
            if v < 0 {
                return Err(Refusal::new(
                    if k.ends_with("_frames") {
                        "E_NEGATIVE_FRAMES"
                    } else {
                        "E_FRAME_ROW_NEGATIVE"
                    },
                    format!("{id}.{k}"),
                ));
            }
        }
    }
    Ok(t.clone())
}

/// Deterministic frame sim. `hits` is a list of frames at which a
/// hit with this row lands on one target. A hit inside the target's
/// post-hit invincibility window is a no-op. A landed hit applies
/// damage (hp floored at 0), sets stun and invincibility windows
/// from the hit frame, and accumulates knockback. Pure integer
/// arithmetic, frames processed in ascending order: twin runs are
/// byte-identical.
pub fn frame_sim(row: &Value, target_hp: i64, hits: &[i64]) -> Result<Value> {
    let mut hp = target_hp;
    let mut stun_until: i64 = -1;
    let mut invincible_until: i64 = -1;
    let mut knockback_total: i64 = 0;
    let mut landed: i64 = 0;
    let mut sorted: Vec<i64> = hits.to_vec();
    sorted.sort_unstable();
    for frame in sorted {
        if frame < 0 {
            return Err(Refusal::new("E_NEGATIVE_FRAMES", "hit frame"));
        }
        if frame < invincible_until {
            continue;
        }
        hp = (hp - get_i64(row, "damage")).max(0);
        landed += 1;
        stun_until = frame + get_i64(row, "hit_stun_frames");
        invincible_until = frame + get_i64(row, "invincibility_frames");
        knockback_total += get_i64(row, "knockback_milli");
    }
    Ok(obj_of(vec![
        ("hp", Value::from(hp)),
        ("landed_hits", Value::from(landed)),
        ("stun_until", Value::from(stun_until)),
        ("invincible_until", Value::from(invincible_until)),
        ("knockback_total_milli", Value::from(knockback_total)),
    ]))
}

// ---------------------------------------------------------------- subsystem seam (M-14)
pub fn validate_subsystem(t: &Value) -> Result<Value> {
    check_header(t, "subsystem")?;
    if rows(t).len() != 1 {
        return Err(Refusal::new("E_SHAPE", "subsystem carries exactly one row"));
    }
    let r = &rows(t)[0];
    for k in ["cast_ref", "economy_ref"] {
        let v = r.get(k).and_then(Value::as_str).unwrap_or("");
        if v.is_empty() {
            return Err(Refusal::new(
                "E_SUBSYSTEM_SEAM",
                format!("{k} must name the shared boundary"),
            ));
        }
    }
    for k in ["reward_currency", "entry_currency"] {
        let v = r.get(k).and_then(Value::as_str).unwrap_or("");
        if v.is_empty() {
            return Err(Refusal::new("E_SUBSYSTEM_SEAM", format!("{k} required")));
        }
    }
    if r.get("shares_cast") != Some(&Value::Bool(true))
        || r.get("shares_economy") != Some(&Value::Bool(true))
    {
        return Err(Refusal::new(
            "E_SUBSYSTEM_SEAM",
            "battle is a subsystem: cast and economy are shared, not copied",
        ));
    }
    Ok(t.clone())
}

// ---------------------------------------------------------------- dispatch
/// Standalone validation for the kinds that carry one (mirrors the
/// reference implementation's VALIDATORS table; case kinds and
/// cross-table kinds are validated through their own entry points).
pub fn validate_table(t: &Value) -> Result<Value> {
    let kind = if t.is_object() {
        t.get("kind").and_then(Value::as_str).unwrap_or("")
    } else {
        ""
    };
    match kind {
        "difficulty" => validate_difficulty(t),
        "skill" => validate_skills(t),
        "phase_fsm" => validate_phases(t),
        "subsystem" => validate_subsystem(t),
        "frame_row" => validate_frame_rows(t),
        "buff" => validate_buffs(t),
        other => Err(Refusal::new(
            "E_KIND",
            format!("standalone validation not defined for {other}"),
        )),
    }
}
