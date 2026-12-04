//! `combo-graph/1` — the combo graph as data beside the record set.
//!
//! Nodes are attack ids; an edge names a follow-up attack and the
//! forgiveness window (in frames at the source record's rate) during
//! which the follow-up input is still accepted after the source attack
//! finishes — Pure Onyx's `ComboTree`/`ComboNode` plus its named
//! combo-forgiveness check (MEC-10), as data.
//!
//! Validation: every edge endpoint must name a known attack
//! (`DanglingComboRef`), and a cycle is refused only when it has **no
//! exit** — no edge from any cycle member to a non-member
//! (`ComboCycleNoExit`). A cycle with an exit is a legal looping
//! combo string.

use std::collections::BTreeSet;

use crate::doc::Obj;
use crate::error::CombatError;
use crate::json::{self, Value};

/// The format name carried in every combo-graph document.
pub const FORMAT: &str = "combo-graph/1";

const CTX: &str = "combo-graph/1";

/// Maximum edges in one graph.
pub const MAX_EDGES: usize = 1024;

/// One follow-up edge: after `from` finishes, `to` may be started
/// within `forgiveness_frames`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComboEdge {
    pub from: String,
    pub to: String,
    pub forgiveness_frames: u32,
}

/// One `combo-graph/1` document. Edges are stored sorted by
/// `(from, to)` — the canonical order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ComboGraph {
    pub edges: Vec<ComboEdge>,
}

impl ComboGraph {
    /// The follow-ups of one attack: every edge out of `id`, in
    /// canonical order. This is the crate's `combo_followups` API —
    /// pure, deterministic, integer-only.
    pub fn followups<'a>(&'a self, id: &'a str) -> impl Iterator<Item = &'a ComboEdge> + 'a {
        self.edges.iter().filter(move |e| e.from == id)
    }
}

/// Parse a `combo-graph/1` document (canonicalises edge order).
/// # Errors
///
/// Returns a [`CombatError`] naming the first refusal.
pub fn parse_combo_graph(text: &str) -> Result<ComboGraph, CombatError> {
    let value = json::parse(text)?;
    let mut obj = Obj::new(CTX, &value)?;
    obj.check_format(FORMAT)?;
    let items = obj.req_array("edges")?;
    obj.finish()?;
    if items.len() > MAX_EDGES {
        return Err(CombatError::TooManyEntries {
            field: "edges",
            count: items.len(),
            max: MAX_EDGES,
        });
    }
    let mut edges: Vec<ComboEdge> = Vec::new();
    for item in &items {
        let mut eobj = Obj::new("combo-graph/1.edges[]", item)?;
        let from = eobj.req_id("from")?;
        let to = eobj.req_id("to")?;
        let forgiveness_frames = eobj.req_frames("forgiveness_frames")?;
        eobj.finish()?;
        if edges
            .iter()
            .any(|e: &ComboEdge| e.from == from && e.to == to)
        {
            return Err(CombatError::DuplicateListEntry {
                field: "edges",
                value: format!("{from}->{to}"),
            });
        }
        edges.push(ComboEdge {
            from,
            to,
            forgiveness_frames,
        });
    }
    edges.sort_by(|a, b| a.from.cmp(&b.from).then_with(|| a.to.cmp(&b.to)));
    Ok(ComboGraph { edges })
}

/// Validate a graph against the set of known attack ids.
/// # Errors
///
/// Returns [`CombatError::DanglingComboRef`] or [`CombatError::ComboCycleNoExit`] as named.
pub fn validate_combo_graph(
    graph: &ComboGraph,
    attack_ids: &BTreeSet<String>,
) -> Result<(), CombatError> {
    for edge in &graph.edges {
        if !attack_ids.contains(&edge.from) || !attack_ids.contains(&edge.to) {
            return Err(CombatError::DanglingComboRef {
                from: edge.from.clone(),
                to: edge.to.clone(),
            });
        }
    }
    // Nodes on a cycle: a node that can reach itself in >= 1 steps.
    let mut cycle_nodes: BTreeSet<&str> = BTreeSet::new();
    for edge in &graph.edges {
        if reaches(graph, &edge.to, &edge.from) {
            cycle_nodes.insert(edge.from.as_str());
            cycle_nodes.insert(edge.to.as_str());
        }
    }
    if cycle_nodes.is_empty() {
        return Ok(());
    }
    // A cycle is legal iff some member has an edge leaving the cycle.
    let has_exit = graph
        .edges
        .iter()
        .any(|e| cycle_nodes.contains(e.from.as_str()) && !cycle_nodes.contains(e.to.as_str()));
    if !has_exit {
        return Err(CombatError::ComboCycleNoExit {
            nodes: cycle_nodes.iter().map(|s| (*s).to_owned()).collect(),
        });
    }
    Ok(())
}

/// Bounded reachability over the edge list (graphs are capped at
/// [`MAX_EDGES`], so this is bounded work).
fn reaches(graph: &ComboGraph, start: &str, target: &str) -> bool {
    let mut seen: BTreeSet<&str> = BTreeSet::new();
    let mut stack: Vec<&str> = vec![start];
    while let Some(node) = stack.pop() {
        if node == target {
            return true;
        }
        if !seen.insert(node) {
            continue;
        }
        for edge in graph.followups(node) {
            stack.push(edge.to.as_str());
        }
    }
    false
}

/// Serialise a graph in canonical form.
#[must_use]
pub fn serialize_combo_graph(graph: &ComboGraph) -> String {
    json::write(&combo_graph_value(graph))
}

/// The canonical JSON value of a graph.
#[must_use]
pub fn combo_graph_value(graph: &ComboGraph) -> Value {
    Value::Object(vec![
        ("format".into(), Value::Str(FORMAT.to_owned())),
        (
            "edges".into(),
            Value::Array(
                graph
                    .edges
                    .iter()
                    .map(|e| {
                        Value::Object(vec![
                            ("from".into(), Value::Str(e.from.clone())),
                            ("to".into(), Value::Str(e.to.clone())),
                            (
                                "forgiveness_frames".into(),
                                Value::Int(i64::from(e.forgiveness_frames)),
                            ),
                        ])
                    })
                    .collect(),
            ),
        ),
    ])
}
