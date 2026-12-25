//! pattern — garment patterns as spec data (`garment-pattern/1`).
//!
//! A pattern is a set of 2D panels whose outlines are absolute
//! millimetres (never body-relative, never a mesh), a sew map
//! pairing panel edges, and a per-panel placement decision:
//! `bind` (the panel follows the body surface) or `simulate`
//! (the panel is cloth-simulated). Those are the whole
//! mechanism: pattern-as-data, sew, bind-vs-simulate per piece.
//!
//! The panel-class vocabulary is closed and SFW-only in this
//! tree: bodice-front, bodice-back, sleeve, skirt-panel,
//! trouser-leg, collar, cuff. Any other class is refused by
//! name — there is no extension point and no other class can
//! be smuggled in as a free string.
//!
//! Fitting a pattern to a posed figure checks the joints: a
//! panel placed over a segment chain that bends at a joint
//! must declare a bend line at the joint's distance along the
//! panel (within tolerance), and the panel must cover the
//! chain's length plus its ease. A panel that would fold
//! across an unmarked joint fails the check by name.

use serde_json::{Map, Value};

use crate::canonical::to_canonical_json;
use crate::template::{GarmentError, GarmentResult, MAX_DOC_BYTES};

/// The closed SFW panel-class vocabulary of this tree.
pub const PANEL_CLASSES: &[&str] = &[
    "bodice-front",
    "bodice-back",
    "sleeve",
    "skirt-panel",
    "trouser-leg",
    "collar",
    "cuff",
];
/// Sew-edge length agreement tolerance, millimetres.
pub const SEW_TOLERANCE_MM: f64 = 1.0;
/// Bend-line placement tolerance, millimetres.
pub const BEND_TOLERANCE_MM: f64 = 2.0;
/// A joint bending at least this far (degrees) needs a
/// declared bend line on every panel crossing it.
pub const BEND_REQUIRED_DEG: f64 = 20.0;
/// Hard bound on panels in one pattern.
pub const MAX_PATTERN_PANELS: usize = 64;
/// Hard bound on outline points in one panel.
pub const MAX_OUTLINE_POINTS: usize = 128;

fn err(code: &'static str, msg: impl Into<String>) -> GarmentError {
    GarmentError::new(code, msg.into())
}

/// Per-panel placement decision.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Placement {
    Bind,
    Simulate,
}

impl Placement {
    pub fn name(self) -> &'static str {
        match self {
            Placement::Bind => "bind",
            Placement::Simulate => "simulate",
        }
    }
}

/// One pattern panel: an absolute-millimetre 2D outline.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternPanel {
    pub name: String,
    pub class: String,
    /// Outline points, `[x_mm, y_mm]`, in order.
    pub outline_mm: Vec<[f64; 2]>,
    /// Named edges as `[start_point, end_point]` index pairs
    /// into the outline, with the edge's name.
    pub edges: Vec<(String, usize, usize)>,
    pub placement: Placement,
    /// Distance along the panel's length axis (mm from its
    /// first outline point's y) of its declared bend line.
    pub bend_line_mm: Option<f64>,
}

impl PatternPanel {
    /// Length of one named edge, millimetres.
    pub fn edge_len_mm(&self, edge: &str) -> GarmentResult<f64> {
        let (_, a, b) = self
            .edges
            .iter()
            .find(|(n, _, _)| n == edge)
            .ok_or_else(|| err("GTM-PATTERN-EDGE", format!("panel {}: no edge `{edge}`", self.name)))?;
        let (p, q) = (self.outline_mm[*a], self.outline_mm[*b]);
        Ok(((q[0] - p[0]).powi(2) + (q[1] - p[1]).powi(2)).sqrt())
    }
    /// Panel length: outline y-extent, millimetres.
    pub fn length_mm(&self) -> f64 {
        let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
        for p in &self.outline_mm {
            lo = lo.min(p[1]);
            hi = hi.max(p[1]);
        }
        hi - lo
    }
}

/// One sew pairing: two named edges joined.
#[derive(Debug, Clone, PartialEq)]
pub struct SewPair {
    pub a_panel: String,
    pub a_edge: String,
    pub b_panel: String,
    pub b_edge: String,
}

/// A parsed, validated `garment-pattern/1` document.
#[derive(Debug, Clone, PartialEq)]
pub struct PatternDoc {
    pub id: String,
    pub panels: Vec<PatternPanel>,
    pub sews: Vec<SewPair>,
    value: Value,
}

impl PatternDoc {
    pub fn parse(text: &str) -> GarmentResult<PatternDoc> {
        if text.len() > MAX_DOC_BYTES {
            return Err(err("GTM-PARSE", "pattern document over the size bound"));
        }
        let value: Value =
            serde_json::from_str(text).map_err(|e| err("GTM-PARSE", format!("malformed JSON: {e}")))?;
        let obj = value
            .as_object()
            .ok_or_else(|| err("GTM-PARSE", "pattern: expected an object"))?;
        check_fields(obj, &["format", "id", "panels", "sews"], "garment-pattern")?;
        if obj["format"].as_str() != Some("garment-pattern/1") {
            return Err(err(
                "GTM-PATTERN-FORMAT",
                "pattern: format is not garment-pattern/1",
            ));
        }
        let id = req_str(obj, "id", "garment-pattern")?;
        let panel_vals = obj["panels"]
            .as_array()
            .ok_or_else(|| err("GTM-PARSE", "pattern.panels: must be an array"))?;
        if panel_vals.is_empty() || panel_vals.len() > MAX_PATTERN_PANELS {
            return Err(err(
                "GTM-BOUND",
                format!("pattern: panel count {} outside 1..={MAX_PATTERN_PANELS}", panel_vals.len()),
            ));
        }
        let mut panels = Vec::new();
        for v in panel_vals {
            panels.push(parse_panel(v)?);
        }
        let mut sews = Vec::new();
        for v in obj["sews"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
            let so = v
                .as_object()
                .ok_or_else(|| err("GTM-PARSE", "pattern.sews[]: expected an object"))?;
            check_fields(so, &["a", "b"], "pattern.sew")?;
            let (ap, ae) = parse_ref(&so["a"])?;
            let (bp, be) = parse_ref(&so["b"])?;
            sews.push(SewPair {
                a_panel: ap,
                a_edge: ae,
                b_panel: bp,
                b_edge: be,
            });
        }
        let doc = PatternDoc {
            id,
            panels,
            sews,
            value,
        };
        doc.sew_report()?; // sew lengths must agree at parse time
        Ok(doc)
    }

    pub fn panel(&self, name: &str) -> GarmentResult<&PatternPanel> {
        self.panels
            .iter()
            .find(|p| p.name == name)
            .ok_or_else(|| err("GTM-PATTERN-PANEL", format!("pattern: no panel `{name}`")))
    }

    /// Canonical bytes of the source document (freeze form).
    pub fn canonical(&self) -> String {
        to_canonical_json(&self.value)
    }

    /// Verify every sew pair: both edges exist and their
    /// lengths agree within [`SEW_TOLERANCE_MM`].
    pub fn sew_report(&self) -> GarmentResult<SewReport> {
        let mut checks = Vec::new();
        for sew in &self.sews {
            let la = self.panel(&sew.a_panel)?.edge_len_mm(&sew.a_edge)?;
            let lb = self.panel(&sew.b_panel)?.edge_len_mm(&sew.b_edge)?;
            let ok = (la - lb).abs() <= SEW_TOLERANCE_MM;
            if !ok {
                return Err(err(
                    "GTM-PATTERN-SEW",
                    format!(
                        "sew {}.{} ({la:.2} mm) to {}.{} ({lb:.2} mm): lengths disagree beyond {SEW_TOLERANCE_MM} mm",
                        sew.a_panel, sew.a_edge, sew.b_panel, sew.b_edge
                    ),
                ));
            }
            checks.push(SewCheck {
                a: format!("{}.{}", sew.a_panel, sew.a_edge),
                b: format!("{}.{}", sew.b_panel, sew.b_edge),
                len_mm: la,
            });
        }
        Ok(SewReport { checks })
    }

    /// Fit the pattern on a posed figure: every assignment's
    /// panel must cover its chain and carry bend lines at
    /// every joint that bends past [`BEND_REQUIRED_DEG`].
    pub fn fit(&self, figure: &PosedFigure, assignments: &[Assignment]) -> GarmentResult<FitReport> {
        let mut bend_checks = Vec::new();
        for asg in assignments {
            let panel = self.panel(&asg.panel)?;
            let chain = figure
                .chains
                .iter()
                .find(|c| c.name == asg.chain)
                .ok_or_else(|| err("GTM-PATTERN-CHAIN", format!("figure: no chain `{}`", asg.chain)))?;
            let need = chain.length_mm() + asg.ease_mm;
            if panel.length_mm() + f64::EPSILON < need {
                return Err(err(
                    "GTM-PATTERN-FIT",
                    format!(
                        "panel {} is {:.2} mm long; chain {} needs {need:.2} mm incl. ease",
                        panel.name,
                        panel.length_mm(),
                        chain.name
                    ),
                ));
            }
            let mut at = 0.0;
            for seg in &chain.segments {
                at += seg.len_mm;
                if seg.bend_after_deg >= BEND_REQUIRED_DEG {
                    let declared = panel.bend_line_mm.ok_or_else(|| {
                        err(
                            "GTM-PATTERN-BEND",
                            format!(
                                "panel {} crosses joint {} (bend {:.1} deg) with no bend line declared",
                                panel.name, seg.joint, seg.bend_after_deg
                            ),
                        )
                    })?;
                    if (declared - at).abs() > BEND_TOLERANCE_MM {
                        return Err(err(
                            "GTM-PATTERN-BEND",
                            format!(
                                "panel {} bend line at {declared:.2} mm; joint {} is at {at:.2} mm (tolerance {BEND_TOLERANCE_MM} mm)",
                                panel.name, seg.joint
                            ),
                        ));
                    }
                    bend_checks.push(BendCheck {
                        panel: panel.name.clone(),
                        joint: seg.joint.clone(),
                        joint_at_mm: at,
                        bend_line_mm: declared,
                        bend_deg: seg.bend_after_deg,
                    });
                }
            }
        }
        Ok(FitReport { bend_checks })
    }
}

/// Sew verification outcome.
#[derive(Debug, Clone, PartialEq)]
pub struct SewReport {
    pub checks: Vec<SewCheck>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct SewCheck {
    pub a: String,
    pub b: String,
    pub len_mm: f64,
}

/// Fit outcome: the bend-at-joint checks that ran green.
#[derive(Debug, Clone, PartialEq)]
pub struct FitReport {
    pub bend_checks: Vec<BendCheck>,
}
#[derive(Debug, Clone, PartialEq)]
pub struct BendCheck {
    pub panel: String,
    pub joint: String,
    pub joint_at_mm: f64,
    pub bend_line_mm: f64,
    pub bend_deg: f64,
}

/// One segment of a posed chain; `bend_after_deg` is the
/// joint angle at this segment's far end.
#[derive(Debug, Clone, PartialEq)]
pub struct ChainSegment {
    pub joint: String,
    pub len_mm: f64,
    pub bend_after_deg: f64,
}
/// A named chain of segments on the posed figure (one limb).
#[derive(Debug, Clone, PartialEq)]
pub struct PosedChain {
    pub name: String,
    pub segments: Vec<ChainSegment>,
}
impl PosedChain {
    pub fn length_mm(&self) -> f64 {
        self.segments.iter().map(|s| s.len_mm).sum()
    }
}
/// A posed figure: named chains only — the fit surface.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct PosedFigure {
    pub chains: Vec<PosedChain>,
}
/// Panel-to-chain assignment with its ease allowance.
#[derive(Debug, Clone, PartialEq)]
pub struct Assignment {
    pub panel: String,
    pub chain: String,
    pub ease_mm: f64,
}

fn check_fields(obj: &Map<String, Value>, allowed: &[&str], ctx: &str) -> GarmentResult<()> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            return Err(err("GTM-FIELD", format!("{ctx}: unknown field `{key}`")));
        }
    }
    Ok(())
}
fn req_str(obj: &Map<String, Value>, field: &str, ctx: &str) -> GarmentResult<String> {
    obj.get(field)
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .ok_or_else(|| err("GTM-PARSE", format!("{ctx}: field `{field}` must be a string")))
}
fn parse_ref(v: &Value) -> GarmentResult<(String, String)> {
    let s = v
        .as_str()
        .ok_or_else(|| err("GTM-PARSE", "sew ref must be a string `panel.edge`"))?;
    let (p, e) = s
        .split_once('.')
        .ok_or_else(|| err("GTM-PARSE", format!("sew ref `{s}` is not `panel.edge`")))?;
    Ok((p.to_string(), e.to_string()))
}

fn parse_panel(v: &Value) -> GarmentResult<PatternPanel> {
    let obj = v
        .as_object()
        .ok_or_else(|| err("GTM-PARSE", "pattern panel: expected an object"))?;
    check_fields(
        obj,
        &["name", "class", "outline_mm", "edges", "placement", "bend_line_mm"],
        "pattern panel",
    )?;
    let name = req_str(obj, "name", "pattern panel")?;
    let class = req_str(obj, "class", "pattern panel")?;
    if !PANEL_CLASSES.contains(&class.as_str()) {
        return Err(err(
            "GTM-PATTERN-CLASS",
            format!(
                "panel {name}: class `{class}` is not in this tree's vocabulary ({})",
                PANEL_CLASSES.join(" | ")
            ),
        ));
    }
    let outline_raw = obj["outline_mm"]
        .as_array()
        .ok_or_else(|| err("GTM-PARSE", format!("panel {name}: outline_mm must be an array")))?;
    if outline_raw.len() < 3 || outline_raw.len() > MAX_OUTLINE_POINTS {
        return Err(err(
            "GTM-BOUND",
            format!("panel {name}: outline points {} outside 3..={MAX_OUTLINE_POINTS}", outline_raw.len()),
        ));
    }
    let mut outline_mm = Vec::new();
    for p in outline_raw {
        let a = p.as_array().filter(|a| a.len() == 2).ok_or_else(|| {
            err("GTM-PARSE", format!("panel {name}: outline point must be [x_mm, y_mm]"))
        })?;
        let (x, y) = (a[0].as_f64(), a[1].as_f64());
        match (x, y) {
            (Some(x), Some(y)) if x.is_finite() && y.is_finite() => outline_mm.push([x, y]),
            _ => return Err(err("GTM-PARSE", format!("panel {name}: outline point not finite"))),
        }
    }
    let mut edges = Vec::new();
    for e in obj["edges"].as_array().map(|a| a.as_slice()).unwrap_or(&[]) {
        let eo = e
            .as_object()
            .ok_or_else(|| err("GTM-PARSE", format!("panel {name}: edge must be an object")))?;
        check_fields(eo, &["name", "from", "to"], "pattern edge")?;
        let ename = req_str(eo, "name", "pattern edge")?;
        let from = eo["from"].as_u64().ok_or_else(|| err("GTM-PARSE", "edge.from must be an index"))? as usize;
        let to = eo["to"].as_u64().ok_or_else(|| err("GTM-PARSE", "edge.to must be an index"))? as usize;
        if from >= outline_mm.len() || to >= outline_mm.len() {
            return Err(err("GTM-BOUND", format!("panel {name}: edge `{ename}` index out of outline")));
        }
        edges.push((ename, from, to));
    }
    let placement = match obj["placement"].as_str() {
        Some("bind") => Placement::Bind,
        Some("simulate") => Placement::Simulate,
        other => {
            return Err(err(
                "GTM-PATTERN-PLACEMENT",
                format!("panel {name}: placement {other:?} is not bind | simulate"),
            ))
        }
    };
    let bend_line_mm = match obj.get("bend_line_mm") {
        None | Some(Value::Null) => None,
        Some(v) => Some(
            v.as_f64()
                .ok_or_else(|| err("GTM-PARSE", format!("panel {name}: bend_line_mm must be a number")))?,
        ),
    };
    Ok(PatternPanel {
        name,
        class,
        outline_mm,
        edges,
        placement,
        bend_line_mm,
    })
}
