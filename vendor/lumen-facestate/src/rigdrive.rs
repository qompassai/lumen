//! `estate-rigmap/1` — the pose/hand rig contract, lumen's
//! authoring: drives rig targets from `estate-faceparams/1`
//! group channels (grill item 3 follow-on; the consumer
//! lumen's item 3 leg named as missing when it reported group
//! channels mapped-or-refused with no rig target to drive).
//!
//! The mapping is data, not code: the canonical map document
//! (`data/estate-rigmap-1.json`, spec in
//! `data/estate-rigmap-1.md`) declares the rig space, the
//! landmark→rig rotation, the root point, the named bone set
//! (endpoints over group landmarks), and the rest pose. This
//! module interprets that document: per frame, each bone's
//! direction (`to − from`, carried into rig space) is rotated
//! from its rest direction by the shortest-arc quaternion.
//!
//! This module is lumen's own implementation of the contract,
//! written against the format document — the twin of
//! torogao's rigdrive in torogao's tree, under the
//! engine-separation doctrine (equivalent tooling in both
//! engines, each in its own tree, no shared code). The map
//! document is the engine-agnostic contract data, carried in
//! this tree as lumen's own artefact. Refusal codes carry the
//! `LM-RD-` prefix (lumen rigdrive), where torogao's carry
//! `TG-RD-`; the refusal classes and the drive semantics are
//! the contract's, and the two drives reconcile on the takes
//! of record.
//!
//! Validation runs against the group spec AS AMENDED
//! 2026-12-28 (the range cure): pose X −1..3, Y −1..6,
//! Z −5..5, V 0..1 — pose landmarks are the model's
//! extrapolated body estimate, so the envelope is a sanity
//! bound, not a frame clamp; hand ranges are unchanged
//! (X/Y 0..1, Z −2..2). The channel tables below derive from
//! this crate's own [`GROUP_SPEC`] — the amended spec of
//! record — so the drive can never drift from the reader's
//! table. A take header declaring pre-amendment ranges is
//! driven against the current spec, with the divergence named
//! ([`LM_RD_HEADER`]); the takes of record predate the
//! amendment, and the real take's ankle Y reaches 3.32, which
//! the falsified 0..1 envelope would refuse.
//!
//! Refusals are named, never silent: a take declaring no
//! groups refuses whole ([`LM_RD_NO_GROUPS`]); a frame whose
//! pose group is absent is refused whole (never held, never
//! rest-filled); a bone that cannot be driven in a frame is
//! named with the reason; and every channel with no rig
//! target is listed in the report's `undriven` census.
//! Nothing is dropped silently.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::error::{FacestateError, FacestateResult};
use crate::faceparams::{FACEPARAMS_FORMAT, GROUP_SPEC};

/// The rigmap document format this module interprets.
pub const RIGMAP_FORMAT: &str = "estate-rigmap/1";
/// The driven target stream format.
pub const RIGDRIVE_FORMAT: &str = "lumen-rigdrive/1";
/// The drive report format.
pub const RIGDRIVE_REPORT_FORMAT: &str = "lumen-rigdrive-report/1";
/// The take's format token is not `estate-faceparams/1`.
pub const LM_RD_FORMAT: &str = "LM-RD-FORMAT";
/// A take line or block is not the JSON shape the format
/// carries.
pub const LM_RD_TYPE: &str = "LM-RD-TYPE";
/// The rigmap document itself is unsound.
pub const LM_RD_MAP: &str = "LM-RD-MAP";
/// A group id the contract does not carry.
pub const LM_RD_UNKNOWN_GROUP: &str = "LM-RD-UNKNOWN-GROUP";
/// A channel id outside the group's spec table.
pub const LM_RD_UNKNOWN_CHANNEL: &str = "LM-RD-UNKNOWN-CHANNEL";
/// A value outside its channel's amended spec range.
pub const LM_RD_RANGE: &str = "LM-RD-RANGE";
/// Nothing to drive: no groups declared, or no frame
/// carries the pose group.
pub const LM_RD_NO_GROUPS: &str = "LM-RD-NO-GROUPS";
/// A header declares pre-amendment ranges; the drive
/// proceeds against the current spec (warning).
pub const LM_RD_HEADER: &str = "LM-RD-HEADER";

/// The groups this contract consumes, in spec order.
pub const RIG_GROUPS: &[&str] = &["pose", "hand_left", "hand_right"];

/// The landmark name prefixes of one group, in topology
/// order, derived from the group's channel table in
/// [`GROUP_SPEC`]. `None` for a group this contract does not
/// carry.
pub fn group_landmarks(group: &str) -> Option<Vec<&'static str>> {
    let spec = GROUP_SPEC.iter().find(|g| g.id == group)?;
    let mut out: Vec<&'static str> = Vec::new();
    for channel in spec.channels {
        let name = channel
            .id
            .rsplit_once('_')
            .map(|(name, _)| name)
            .unwrap_or(channel.id);
        if !out.contains(&name) {
            out.push(name);
        }
    }
    Some(out)
}

/// The canonical channel table of one group under the current
/// spec: `(channel id, min, max)` in topology order. Empty
/// for an unknown group.
pub fn group_channels(group: &str) -> Vec<(String, f64, f64)> {
    match GROUP_SPEC.iter().find(|g| g.id == group) {
        Some(spec) => spec
            .channels
            .iter()
            .map(|c| (c.id.to_string(), c.min, c.max))
            .collect(),
        None => Vec::new(),
    }
}

/// One named finding of a drive: a stable `LM-RD-` code, a
/// severity (`"error"` or `"warning"`), the subject it
/// attaches to, and the human message. Whole-drive refusals
/// surface as the [`FacestateError`] the drive returns (code
/// and message); warnings ride here and in the report.
#[derive(Debug, Clone, PartialEq)]
pub struct RigFinding {
    /// The stable `LM-RD-` code.
    pub code: &'static str,
    /// `"error"` or `"warning"`.
    pub severity: &'static str,
    /// The header path, frame, group, or bone the finding
    /// attaches to.
    pub subject: String,
    /// The human-readable explanation.
    pub message: String,
}

fn refusal(code: &'static str, message: String) -> FacestateError {
    FacestateError::new(code, message)
}

fn warn(code: &'static str, subject: String, message: String) -> RigFinding {
    RigFinding {
        code,
        severity: "warning",
        subject,
        message,
    }
}

fn jget<'a>(value: &'a Value, key: &str) -> &'a Value {
    value.get(key).unwrap_or(&Value::Null)
}

fn str_field(value: &Value, key: &str) -> String {
    jget(value, key).as_str().unwrap_or("").to_string()
}

fn num_str(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

// ----------------------------------------------------------------
// The map document.

/// One bone endpoint: a landmark, or the midpoint of two.
#[derive(Debug, Clone)]
pub enum Endpoint {
    /// A single landmark of the bone's group.
    Landmark(String),
    /// The midpoint of two landmarks of the bone's group.
    Midpoint(String, String),
}

impl Endpoint {
    fn landmarks(&self) -> Vec<&str> {
        match self {
            Endpoint::Landmark(a) => vec![a],
            Endpoint::Midpoint(a, b) => vec![a, b],
        }
    }

    /// Evaluates the endpoint in a frame's group block; `None`
    /// names the first absent channel in `missing`.
    fn eval(
        &self,
        block: &serde_json::Map<String, Value>,
        missing: &mut Option<String>,
    ) -> Option<[f64; 3]> {
        let point = |name: &str, missing: &mut Option<String>| -> Option<[f64; 3]> {
            let mut out = [0.0; 3];
            for (k, axis) in ["X", "Y", "Z"].iter().enumerate() {
                let cid = format!("{name}_{axis}");
                match block.get(&cid).and_then(Value::as_f64) {
                    Some(v) => out[k] = v,
                    None => {
                        if missing.is_none() {
                            *missing = Some(cid);
                        }
                        return None;
                    }
                }
            }
            Some(out)
        };
        match self {
            Endpoint::Landmark(a) => point(a, missing),
            Endpoint::Midpoint(a, b) => {
                let pa = point(a, missing)?;
                let pb = point(b, missing)?;
                Some([
                    (pa[0] + pb[0]) / 2.0,
                    (pa[1] + pb[1]) / 2.0,
                    (pa[2] + pb[2]) / 2.0,
                ])
            }
        }
    }

    /// Evaluates the endpoint against rest landmark positions.
    fn eval_rest(&self, rest: &BTreeMap<String, [f64; 3]>) -> Option<[f64; 3]> {
        match self {
            Endpoint::Landmark(a) => rest.get(a).copied(),
            Endpoint::Midpoint(a, b) => {
                let pa = rest.get(a)?;
                let pb = rest.get(b)?;
                Some([
                    (pa[0] + pb[0]) / 2.0,
                    (pa[1] + pb[1]) / 2.0,
                    (pa[2] + pb[2]) / 2.0,
                ])
            }
        }
    }
}

/// One named rig target.
#[derive(Debug, Clone)]
pub struct RigBone {
    /// The target id (`{group}.{Name}`).
    pub id: String,
    /// The group the bone's endpoints live in.
    pub group: String,
    /// The proximal endpoint.
    pub from: Endpoint,
    /// The distal endpoint.
    pub to: Endpoint,
}

/// A parsed, validated `estate-rigmap/1` document, with rest
/// directions precomputed per bone.
#[derive(Debug, Clone)]
pub struct RigMap {
    /// The root target's id.
    pub root_id: String,
    /// The group the root point lives in.
    pub root_group: String,
    /// The root point endpoint.
    pub root_point: Endpoint,
    /// The scale applied to the root position.
    pub root_scale: f64,
    /// The named targets, in map order.
    pub bones: Vec<RigBone>,
    rest_dirs: Vec<[f64; 3]>,
    to_rig: [[f64; 3]; 3],
    rest: BTreeMap<String, BTreeMap<String, [f64; 3]>>,
}

impl RigMap {
    /// The target ids, in map order.
    pub fn target_ids(&self) -> Vec<String> {
        self.bones.iter().map(|b| b.id.clone()).collect()
    }

    /// The rest position of one landmark of one group.
    pub fn rest_landmark(&self, group: &str, name: &str) -> Option<[f64; 3]> {
        self.rest.get(group)?.get(name).copied()
    }
}

fn parse_endpoint(value: &Value, group: &str) -> FacestateResult<Endpoint> {
    let known = |name: &str| -> FacestateResult<()> {
        let ok = group_landmarks(group)
            .map(|list| list.contains(&name))
            .unwrap_or(false);
        if ok {
            Ok(())
        } else {
            Err(refusal(
                LM_RD_MAP,
                format!("rigmap endpoint landmark '{name}' is not a landmark of group '{group}'"),
            ))
        }
    };
    if let Some(name) = value.as_str() {
        known(name)?;
        return Ok(Endpoint::Landmark(name.to_string()));
    }
    if let Some(pair) = jget(value, "midpoint").as_array()
        && pair.len() == 2
    {
        let a = pair[0].as_str().unwrap_or("");
        let b = pair[1].as_str().unwrap_or("");
        known(a)?;
        known(b)?;
        return Ok(Endpoint::Midpoint(a.to_string(), b.to_string()));
    }
    Err(refusal(
        LM_RD_MAP,
        "rigmap endpoint is neither a landmark name nor a {midpoint: [a, b]} pair".into(),
    ))
}

/// Reads and validates one `estate-rigmap/1` document.
/// Refuses by name ([`LM_RD_MAP`]) on the first unsound
/// element: bad format token, a non-finite or misshapen
/// matrix or rest position, an endpoint naming a landmark
/// outside its group, a duplicate or missing bone set, an
/// incomplete rest pose, or a degenerate rest direction.
pub fn load_rigmap(text: &str) -> FacestateResult<RigMap> {
    let doc: Value = serde_json::from_str(text)
        .map_err(|e| refusal(LM_RD_MAP, format!("rigmap document is not JSON: {e}")))?;
    if str_field(&doc, "format") != RIGMAP_FORMAT {
        return Err(refusal(
            LM_RD_MAP,
            format!("format is not '{RIGMAP_FORMAT}'"),
        ));
    }
    // to_rig_matrix: 3x3 finite numbers.
    let mut to_rig = [[0.0f64; 3]; 3];
    match jget(&doc, "to_rig_matrix").as_array() {
        Some(rows) if rows.len() == 3 => {
            for (r, row) in rows.iter().enumerate() {
                match row.as_array() {
                    Some(cols) if cols.len() == 3 => {
                        for (c, cell) in cols.iter().enumerate() {
                            match cell.as_f64() {
                                Some(v) if v.is_finite() => to_rig[r][c] = v,
                                _ => {
                                    return Err(refusal(
                                        LM_RD_MAP,
                                        format!("to_rig_matrix[{r}][{c}] is not a finite number"),
                                    ));
                                }
                            }
                        }
                    }
                    _ => {
                        return Err(refusal(
                            LM_RD_MAP,
                            format!("to_rig_matrix row {r} is not a 3-array"),
                        ));
                    }
                }
            }
        }
        _ => {
            return Err(refusal(
                LM_RD_MAP,
                "to_rig_matrix is not a 3x3 array".into(),
            ));
        }
    }
    // Rest landmarks, as declared; completeness is checked
    // below, once the used groups are known.
    let mut rest: BTreeMap<String, BTreeMap<String, [f64; 3]>> = BTreeMap::new();
    if let Some(groups) = jget(&doc, "rest_landmarks").as_object() {
        for (gid, table) in groups {
            let mut out = BTreeMap::new();
            if let Some(table) = table.as_object() {
                for (name, pos) in table {
                    match pos.as_array() {
                        Some(p) if p.len() == 3 => {
                            let mut arr = [0.0; 3];
                            for (k, cell) in p.iter().enumerate() {
                                match cell.as_f64() {
                                    Some(v) if v.is_finite() => arr[k] = v,
                                    _ => {
                                        return Err(refusal(
                                            LM_RD_MAP,
                                            "rest position is not three finite numbers".into(),
                                        ));
                                    }
                                }
                            }
                            out.insert(name.clone(), arr);
                        }
                        _ => {
                            return Err(refusal(
                                LM_RD_MAP,
                                "rest position is not a 3-array".into(),
                            ));
                        }
                    }
                }
            }
            rest.insert(gid.clone(), out);
        }
    }
    // Root.
    let root_doc = jget(&doc, "root");
    let root_id = str_field(root_doc, "id");
    let root_group = str_field(root_doc, "group");
    let root_scale = jget(root_doc, "scale").as_f64().unwrap_or(1.0);
    let root_point = parse_endpoint(jget(root_doc, "point"), &root_group)?;
    // Bones.
    let mut bones: Vec<RigBone> = Vec::new();
    let mut seen: Vec<String> = Vec::new();
    match jget(&doc, "bones").as_array() {
        Some(list) => {
            for b in list {
                let id = str_field(b, "id");
                let group = str_field(b, "group");
                if group_landmarks(&group).is_none() {
                    return Err(refusal(
                        LM_RD_MAP,
                        format!("bone group '{group}' is not a group of this contract"),
                    ));
                }
                if seen.contains(&id) {
                    return Err(refusal(LM_RD_MAP, format!("duplicate bone id '{id}'")));
                }
                let from = parse_endpoint(jget(b, "from"), &group)?;
                let to = parse_endpoint(jget(b, "to"), &group)?;
                seen.push(id.clone());
                bones.push(RigBone {
                    id,
                    group,
                    from,
                    to,
                });
            }
        }
        None => {
            return Err(refusal(LM_RD_MAP, "rigmap carries no bones array".into()));
        }
    }
    if bones.is_empty() {
        return Err(refusal(LM_RD_MAP, "rigmap carries no bones".into()));
    }
    // Rest completeness: the rest pose is a whole pose — every
    // landmark of every used group must be present.
    let mut used_groups: Vec<&str> = bones.iter().map(|b| b.group.as_str()).collect();
    used_groups.push(root_group.as_str());
    used_groups.sort_unstable();
    used_groups.dedup();
    for gid in &used_groups {
        let Some(landmarks) = group_landmarks(gid) else {
            return Err(refusal(
                LM_RD_MAP,
                format!("group '{gid}' is not a group of this contract"),
            ));
        };
        let table = rest.get(*gid);
        for name in landmarks {
            if table.and_then(|t| t.get(name)).is_none() {
                return Err(refusal(
                    LM_RD_MAP,
                    format!("rest pose carries no position for '{gid}/{name}'"),
                ));
            }
        }
    }
    let apply = |v: [f64; 3]| -> [f64; 3] {
        [
            to_rig[0][0] * v[0] + to_rig[0][1] * v[1] + to_rig[0][2] * v[2],
            to_rig[1][0] * v[0] + to_rig[1][1] * v[1] + to_rig[1][2] * v[2],
            to_rig[2][0] * v[0] + to_rig[2][1] * v[1] + to_rig[2][2] * v[2],
        ]
    };
    let mut rest_dirs = Vec::new();
    for b in &bones {
        let table = &rest[&b.group];
        let f = b.from.eval_rest(table).ok_or_else(|| {
            refusal(
                LM_RD_MAP,
                format!("bone '{}' has an endpoint outside the rest pose", b.id),
            )
        })?;
        let t = b.to.eval_rest(table).ok_or_else(|| {
            refusal(
                LM_RD_MAP,
                format!("bone '{}' has an endpoint outside the rest pose", b.id),
            )
        })?;
        let d = apply([t[0] - f[0], t[1] - f[1], t[2] - f[2]]);
        match norm(d) {
            Some(u) => rest_dirs.push(u),
            None => {
                return Err(refusal(
                    LM_RD_MAP,
                    format!("bone '{}' has a degenerate rest direction", b.id),
                ));
            }
        }
    }
    Ok(RigMap {
        root_id,
        root_group,
        root_point,
        root_scale,
        bones,
        rest_dirs,
        to_rig,
        rest,
    })
}

/// The canonical map shipped in the tree
/// (`data/estate-rigmap-1.json`).
pub fn default_rigmap() -> FacestateResult<RigMap> {
    load_rigmap(include_str!("../data/estate-rigmap-1.json"))
}

// ----------------------------------------------------------------
// Vector math (fixed rules; the format document states them).

fn norm(v: [f64; 3]) -> Option<[f64; 3]> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if !len.is_finite() || len < 1e-12 {
        None
    } else {
        Some([v[0] / len, v[1] / len, v[2] / len])
    }
}

fn cross(a: [f64; 3], b: [f64; 3]) -> [f64; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The shortest-arc quaternion `[w, x, y, z]` carrying unit
/// vector `a` onto unit vector `b`, sign-canonicalised.
fn shortest_arc(a: [f64; 3], b: [f64; 3]) -> [f64; 4] {
    let d = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    let mut q: [f64; 4];
    if d < -1.0 + 1e-12 {
        // Antiparallel: axis = a x e, e the rig axis least
        // aligned with a (first of x, y, z on ties).
        let mut e = [1.0, 0.0, 0.0];
        let mut best = a[0].abs();
        if a[1].abs() < best {
            e = [0.0, 1.0, 0.0];
            best = a[1].abs();
        }
        if a[2].abs() < best {
            e = [0.0, 0.0, 1.0];
        }
        let axis = norm(cross(a, e)).unwrap_or([0.0, 1.0, 0.0]);
        q = [0.0, axis[0], axis[1], axis[2]];
    } else {
        let c = cross(a, b);
        q = [1.0 + d, c[0], c[1], c[2]];
        let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        for x in q.iter_mut() {
            *x /= len;
        }
    }
    // Canonical sign: w > 0, else first nonzero of x, y, z > 0.
    let flip = q[0] < 0.0
        || (q[0] == 0.0
            && (q[1] < 0.0 || (q[1] == 0.0 && (q[2] < 0.0 || (q[2] == 0.0 && q[3] < 0.0)))));
    if flip {
        for x in q.iter_mut() {
            *x = -*x;
        }
    }
    q
}

// ----------------------------------------------------------------
// The drive.

/// One drive outcome: the output stream, the report document,
/// and the drive's findings (warnings; refusals return as the
/// drive's error instead).
#[derive(Debug)]
pub struct RigDrive {
    /// The `lumen-rigdrive/1` JSONL stream.
    pub output: String,
    /// The `lumen-rigdrive-report/1` document.
    pub report: Value,
    /// The drive's findings, in encounter order.
    pub findings: Vec<RigFinding>,
}

/// An aggregated per-frame refusal set for the report.
#[derive(Default)]
struct Refusals {
    /// (code, subject) -> frame indices, in encounter order.
    by_key: BTreeMap<(String, String), Vec<i64>>,
}

impl Refusals {
    fn push(&mut self, code: &str, subject: &str, frame: i64) {
        self.by_key
            .entry((code.to_string(), subject.to_string()))
            .or_default()
            .push(frame);
    }

    fn to_json(&self) -> Value {
        let rows: Vec<Value> = self
            .by_key
            .iter()
            .map(|((code, subject), frames)| {
                json!({"code": code, "subject": subject, "frames": frames})
            })
            .collect();
        Value::Array(rows)
    }
}

/// Drives one take through one rigmap. The take is validated
/// against the current (amended) spec first; any validation
/// refusal refuses the whole drive by name.
pub fn drive_take(text: &str, map: &RigMap) -> FacestateResult<RigDrive> {
    let mut findings: Vec<RigFinding> = Vec::new();
    // Parse: header line + frame lines.
    let mut lines = text.lines().filter(|l| !l.trim().is_empty());
    let Some(first) = lines.next() else {
        return Err(refusal(LM_RD_TYPE, "take carries no header line".into()));
    };
    let header: Value = serde_json::from_str(first)
        .map_err(|e| refusal(LM_RD_TYPE, format!("header line is not JSON: {e}")))?;
    let mut frames: Vec<Value> = Vec::new();
    for line in lines {
        match serde_json::from_str::<Value>(line) {
            Ok(v) => frames.push(v),
            Err(e) => {
                return Err(refusal(LM_RD_TYPE, format!("frame line is not JSON: {e}")));
            }
        }
    }
    if str_field(&header, "format") != FACEPARAMS_FORMAT {
        return Err(refusal(
            LM_RD_FORMAT,
            format!("format is not '{FACEPARAMS_FORMAT}'"),
        ));
    }
    // Declared groups vs the spec of record.
    let mut declared: BTreeMap<String, BTreeMap<String, (f64, f64)>> = BTreeMap::new();
    if let Some(groups) = jget(&header, "groups").as_array() {
        for g in groups {
            let gid = str_field(g, "id");
            let canonical = group_channels(&gid);
            if canonical.is_empty() {
                return Err(refusal(
                    LM_RD_UNKNOWN_GROUP,
                    format!("unknown_group_id: {gid}"),
                ));
            }
            let spec: BTreeMap<String, (f64, f64)> = canonical
                .into_iter()
                .map(|(id, lo, hi)| (id, (lo, hi)))
                .collect();
            let mut chans = BTreeMap::new();
            if let Some(list) = jget(g, "channels").as_array() {
                for c in list {
                    let cid = str_field(c, "id");
                    match spec.get(&cid) {
                        None => {
                            return Err(refusal(
                                LM_RD_UNKNOWN_CHANNEL,
                                format!("unknown_group_channel: {gid}/{cid}"),
                            ));
                        }
                        Some(&(lo, hi)) => {
                            chans.insert(
                                cid,
                                (
                                    jget(c, "min").as_f64().unwrap_or(lo),
                                    jget(c, "max").as_f64().unwrap_or(hi),
                                ),
                            );
                        }
                    }
                }
            }
            declared.insert(gid, chans);
        }
    }
    if declared.is_empty() {
        return Err(refusal(
            LM_RD_NO_GROUPS,
            "take declares no parameter groups; there is nothing to drive".into(),
        ));
    }
    // Header ranges superseded by the amendment: named per
    // group, never silently re-ranged.
    let mut header_notes: Vec<Value> = Vec::new();
    for (gid, chans) in &declared {
        let spec: BTreeMap<String, (f64, f64)> = group_channels(gid)
            .into_iter()
            .map(|(id, lo, hi)| (id, (lo, hi)))
            .collect();
        let superseded = chans
            .iter()
            .filter(|(cid, range)| spec.get(*cid) != Some(range))
            .count();
        if superseded > 0 {
            header_notes.push(json!({
                "code": "header_declared_ranges_superseded",
                "group": gid,
                "channels": superseded,
            }));
            findings.push(warn(
                LM_RD_HEADER,
                format!("header.groups.{gid}"),
                format!(
                    "header_declared_ranges_superseded: {gid} declares pre-amendment ranges for {superseded} channels; values are validated against estate-faceparams/1 as amended 2026-12-28"
                ),
            ));
        }
    }
    // Frame values against the CURRENT spec (not the header's
    // declared ranges — those may predate the amendment).
    for frame in &frames {
        if let Some(g) = jget(frame, "g").as_object() {
            for (gid, block) in g {
                if !declared.contains_key(gid) {
                    return Err(refusal(
                        LM_RD_UNKNOWN_GROUP,
                        format!("unknown_group_id: {gid}"),
                    ));
                }
                let spec: BTreeMap<String, (f64, f64)> = group_channels(gid)
                    .into_iter()
                    .map(|(id, lo, hi)| (id, (lo, hi)))
                    .collect();
                let Some(block) = block.as_object() else {
                    return Err(refusal(
                        LM_RD_TYPE,
                        format!("group block '{gid}' is not a JSON object"),
                    ));
                };
                for (cid, v) in block {
                    match spec.get(cid) {
                        None => {
                            return Err(refusal(
                                LM_RD_UNKNOWN_CHANNEL,
                                format!("unknown_group_channel: {gid}/{cid}"),
                            ));
                        }
                        Some(&(lo, hi)) => match v.as_f64() {
                            Some(value) if value.is_finite() && value >= lo && value <= hi => {}
                            Some(value) => {
                                return Err(refusal(
                                    LM_RD_RANGE,
                                    format!(
                                        "group_channel_out_of_range: {gid}/{cid}={} is outside the amended spec range [{}, {}]",
                                        num_str(value),
                                        num_str(lo),
                                        num_str(hi)
                                    ),
                                ));
                            }
                            None => {
                                return Err(refusal(LM_RD_TYPE, "value is not a number".into()));
                            }
                        },
                    }
                }
            }
        }
    }
    // Drive.
    let apply = |v: [f64; 3]| -> [f64; 3] {
        [
            map.to_rig[0][0] * v[0] + map.to_rig[0][1] * v[1] + map.to_rig[0][2] * v[2],
            map.to_rig[1][0] * v[0] + map.to_rig[1][1] * v[1] + map.to_rig[1][2] * v[2],
            map.to_rig[2][0] * v[0] + map.to_rig[2][1] * v[1] + map.to_rig[2][2] * v[2],
        ]
    };
    let mut refusals = Refusals::default();
    let mut out_lines: Vec<String> = Vec::new();
    let mut target_ids = map.target_ids();
    target_ids.sort();
    out_lines.push(
        json!({
            "format": RIGDRIVE_FORMAT,
            "rigmap": RIGMAP_FORMAT,
            "root": map.root_id,
            "targets": target_ids,
        })
        .to_string(),
    );
    let mut frames_driven = 0usize;
    for (fi, frame) in frames.iter().enumerate() {
        let i = jget(frame, "i").as_i64().unwrap_or(fi as i64);
        let g = jget(frame, "g");
        let pose_block = g.get("pose").and_then(Value::as_object);
        let Some(pose_block) = pose_block else {
            refusals.push("pose_group_absent", "pose", i);
            continue;
        };
        // Root.
        let mut missing: Option<String> = None;
        let Some(root_lm) = map.root_point.eval(pose_block, &mut missing) else {
            refusals.push(
                "channel_absent",
                &format!("{} ({})", map.root_id, missing.as_deref().unwrap_or("?")),
                i,
            );
            continue;
        };
        let root_rig = apply(root_lm);
        let root = [
            root_rig[0] * map.root_scale,
            root_rig[1] * map.root_scale,
            root_rig[2] * map.root_scale,
        ];
        let mut bones_out: BTreeMap<String, Value> = BTreeMap::new();
        for (bi, bone) in map.bones.iter().enumerate() {
            let block = if bone.group == "pose" {
                Some(pose_block)
            } else {
                g.get(&bone.group).and_then(Value::as_object)
            };
            let Some(block) = block else {
                refusals.push("group_absent", &bone.id, i);
                continue;
            };
            let mut missing: Option<String> = None;
            let f = bone.from.eval(block, &mut missing);
            let t = match f {
                Some(_) => bone.to.eval(block, &mut missing),
                None => None,
            };
            let (Some(f), Some(t)) = (f, t) else {
                refusals.push(
                    "channel_absent",
                    &format!("{} ({})", bone.id, missing.as_deref().unwrap_or("?")),
                    i,
                );
                continue;
            };
            let d = apply([t[0] - f[0], t[1] - f[1], t[2] - f[2]]);
            match norm(d) {
                Some(u) => {
                    let q = shortest_arc(map.rest_dirs[bi], u);
                    bones_out.insert(bone.id.clone(), json!(q));
                }
                None => refusals.push("degenerate_bone_direction", &bone.id, i),
            }
        }
        frames_driven += 1;
        out_lines.push(
            json!({
                "i": i,
                "t": jget(frame, "t"),
                "root": root,
                "bones": bones_out,
            })
            .to_string(),
        );
    }
    if frames_driven == 0 {
        return Err(refusal(
            LM_RD_NO_GROUPS,
            "no frame carried the pose group; there is nothing to drive".into(),
        ));
    }
    let output = out_lines.join("\n") + "\n";
    Ok(RigDrive {
        report: drive_report(
            map,
            frames.len(),
            frames_driven,
            &refusals,
            &header_notes,
            &findings,
        ),
        output,
        findings,
    })
}

/// The channels of the contract's groups that no bone or root
/// endpoint consumes — each named, with the reason.
fn undriven_census(map: &RigMap) -> Vec<Value> {
    let mut consumed: Vec<(String, String)> = Vec::new(); // (group, landmark)
    let mut note = |group: &str, ep: &Endpoint| {
        for name in ep.landmarks() {
            consumed.push((group.to_string(), name.to_string()));
        }
    };
    note(&map.root_group, &map.root_point);
    for b in &map.bones {
        note(&b.group, &b.from);
        note(&b.group, &b.to);
    }
    let mut out = Vec::new();
    for group in RIG_GROUPS {
        for (cid, _, _) in group_channels(group) {
            let landmark = cid.rsplit_once('_').map(|(n, _)| n).unwrap_or("");
            let axis = cid.rsplit('_').next().unwrap_or("");
            let used = axis != "V" && consumed.iter().any(|(g, n)| g == group && n == landmark);
            if !used {
                out.push(json!({
                    "channel": format!("{group}/{cid}"),
                    "reason": "no_rig_target",
                }));
            }
        }
    }
    out
}

fn drive_report(
    map: &RigMap,
    frames_in: usize,
    frames_driven: usize,
    refusals: &Refusals,
    header_notes: &[Value],
    findings: &[RigFinding],
) -> Value {
    let mut target_ids = map.target_ids();
    target_ids.sort();
    json!({
        "format": RIGDRIVE_REPORT_FORMAT,
        "rigmap": RIGMAP_FORMAT,
        "root": map.root_id,
        "targets": target_ids,
        "frames_in": frames_in,
        "frames_driven": frames_driven,
        "refusals": refusals.to_json(),
        "undriven": undriven_census(map),
        "header_notes": header_notes,
        "findings": findings
            .iter()
            .map(|f| json!({
                "code": f.code,
                "severity": f.severity,
                "subject": f.subject,
                "message": f.message,
            }))
            .collect::<Vec<_>>(),
    })
}
