//! The parts / loss ledger types (DESIGN section 10.4).
//!
//! One entry per top-level part the validator's census resolves: preserved
//! parts, and the parts semantic fusion consumed — recorded by name and
//! cause, never silently dropped. Parts mode (BUILD-PLAN tranche 4)
//! produces these records; the types live here from the start so the
//! freeze asset (section 9) can carry the ledger unchanged.

use serde::{Deserialize, Serialize};

/// How a part's ledger name was resolved (DESIGN section 10.3, in order).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NameSource {
    /// A construct call carrying `tag='name'`.
    AuthoredTag,
    /// The assembly member's local variable name.
    Variable,
    /// The name of the top-level helper the member calls.
    Helper,
    /// `part_01`, `part_02`, ... in assembly order.
    Positional,
}

/// A part's disposition in the ledger.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "kebab-case")]
pub enum PartStatus {
    /// The part survives as its own node in the parts export.
    Preserved,
    /// Consumed as an operand of a boolean (`gf.union` / `gf.cut` /
    /// `gf.intersect`); `op` names the consuming operation.
    ConsumedByBoolean { op: String },
    /// Merged into another part by a weld-class join; `survivor` names it.
    MergedInto { survivor: String },
    /// The programme's single raw mesh (no assembly structure to preserve).
    SingleMesh,
}

/// One ledger entry: one census-resolved top-level part.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LedgerEntry {
    pub name: String,
    pub source: NameSource,
    /// The part's face count in the parts export, when preserved.
    pub faces: Option<u64>,
    #[serde(flatten)]
    pub status: PartStatus,
    /// Notes the census attaches to the part (escape use, collisions
    /// resolved by suffix, sanitisation), in census order.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// The parts / loss ledger of one programme build.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ledger {
    pub entries: Vec<LedgerEntry>,
    /// The exported result as a whole (tranche 4, additive): the node
    /// a boolean, weld, or single-part build produces, with its fused
    /// face count. Entries-only readers are unaffected.
    #[serde(default)]
    pub result: Option<ResultInfo>,
}

impl Ledger {
    /// Every census-resolved part is accounted for: preserved, or named
    /// with the cause that consumed it. (The accuracy property is checked
    /// against the census by the tranche-4 gate; this is the record.)
    pub fn accounted(&self) -> usize {
        self.entries.len()
    }
}

/// The exported result as a whole: the single node a boolean, weld, or
/// single-part programme produces, with its face count in the fused
/// export. (Additive in the `/1` ledger shape: readers written against
/// the entries-only form are unaffected.)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultInfo {
    pub name: String,
    pub source: NameSource,
    pub faces: Option<u64>,
}

/// The parts driver's runtime report (`parts.json` in the job
/// directory): what the executor's own provenance found, reported
/// independently of the census so the accuracy check compares two
/// derivations of the same structure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartsReport {
    /// `assembly` | `weld-assembly` | `single`: the decomposition the
    /// runtime's provenance supported for this build.
    pub root_shape: String,
    /// The member count of the runtime decomposition, when it had one.
    pub runtime_members: Option<usize>,
    /// Per-member triangle counts as extracted (before quantisation),
    /// in decomposition order; empty for a single root.
    #[serde(default)]
    pub member_faces_extracted: Vec<u64>,
    /// Triangles the parts writer dropped per member (degenerate
    /// after quantisation — the writer's documented rule), parallel
    /// to member_faces_extracted. Absent in older reports: all zero.
    #[serde(default)]
    pub member_degenerate_dropped: Vec<u64>,
    /// The same count for the single result node of a boolean /
    /// welded / single export.
    #[serde(default)]
    pub result_degenerate_dropped: u64,
    /// Triangles extracted for the result as a whole.
    pub result_faces_extracted: u64,
    /// The programme produced more than one `*_result` value; the
    /// decomposition covers `asset_result` and the rest rides in the
    /// fused export only.
    #[serde(default)]
    pub multi_result: bool,
    #[serde(default)]
    pub notes: Vec<String>,
}

/// One named node's face count in a GLB, in node order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GlbNode {
    pub name: String,
    pub faces: u64,
}

/// Read a GLB's JSON chunk (no geometry materialised).
fn glb_json(path: &std::path::Path) -> Result<serde_json::Value, String> {
    let data = std::fs::read(path).map_err(|e| format!("read {}: {e}", path.display()))?;
    if data.len() < 20 || &data[0..4] != b"glTF" {
        return Err(format!("{}: bad GLB magic", path.display()));
    }
    let json_len = u32::from_le_bytes([data[12], data[13], data[14], data[15]]) as usize;
    if &data[16..20] != b"JSON" || 20 + json_len > data.len() {
        return Err(format!("{}: bad JSON chunk header", path.display()));
    }
    serde_json::from_slice(&data[20..20 + json_len])
        .map_err(|e| format!("{}: JSON chunk does not parse: {e}", path.display()))
}

/// Face count of one mesh (sum over triangle primitives).
fn mesh_faces(doc: &serde_json::Value, mesh_idx: u64) -> u64 {
    let count_of = |idx: u64| -> Option<u64> {
        doc.get("accessors")?
            .as_array()?
            .get(idx as usize)?
            .get("count")?
            .as_u64()
    };
    let mut faces = 0;
    if let Some(prims) = doc
        .get("meshes")
        .and_then(|m| m.as_array())
        .and_then(|ms| ms.get(mesh_idx as usize))
        .and_then(|m| m.get("primitives"))
        .and_then(|p| p.as_array())
    {
        for prim in prims {
            if prim.get("mode").and_then(|m| m.as_u64()).unwrap_or(4) != 4 {
                continue;
            }
            let n = if let Some(idx) = prim.get("indices").and_then(|i| i.as_u64()) {
                count_of(idx)
            } else if let Some(pos) = prim
                .get("attributes")
                .and_then(|a| a.get("POSITION"))
                .and_then(|i| i.as_u64())
            {
                count_of(pos)
            } else {
                None
            };
            faces += n.unwrap_or(0) / 3;
        }
    }
    faces
}

/// The named mesh nodes of a parts GLB, in node order: the children of
/// the scene's root node, each with its face count. A fused GLB yields
/// its single result node the same way (it is a scene root itself).
pub fn glb_node_faces(path: &std::path::Path) -> Result<Vec<GlbNode>, String> {
    let doc = glb_json(path)?;
    let nodes = doc
        .get("nodes")
        .and_then(|n| n.as_array())
        .ok_or("GLB carries no nodes")?;
    let scene0 = doc
        .get("scenes")
        .and_then(|s| s.as_array())
        .and_then(|s| s.first())
        .and_then(|s| s.get("nodes"))
        .and_then(|n| n.as_array())
        .cloned()
        .unwrap_or_default();
    let mut out = Vec::new();
    let visit = |idx: u64, out: &mut Vec<GlbNode>| {
        if let Some(node) = nodes.get(idx as usize) {
            if let Some(mesh) = node.get("mesh").and_then(|m| m.as_u64()) {
                out.push(GlbNode {
                    name: node
                        .get("name")
                        .and_then(|n| n.as_str())
                        .unwrap_or("")
                        .to_string(),
                    faces: mesh_faces(&doc, mesh),
                });
            }
        }
    };
    for root in &scene0 {
        let Some(root_idx) = root.as_u64() else { continue };
        let children: Vec<u64> = nodes
            .get(root_idx as usize)
            .and_then(|n| n.get("children"))
            .and_then(|c| c.as_array())
            .map(|c| c.iter().filter_map(|v| v.as_u64()).collect())
            .unwrap_or_default();
        if children.is_empty() {
            visit(root_idx, &mut out);
        } else {
            for c in children {
                visit(c, &mut out);
            }
        }
    }
    Ok(out)
}

/// The ledger accuracy check (DESIGN section 10.4, BUILD-PLAN G-PARTS):
/// the ledger must account for the census exactly, agree with the
/// runtime's own decomposition report, and match the parts export's
/// actual nodes. Any disagreement is a named failure — this check is
/// what the gate's negative control corrupts a ledger to trip.
pub fn verify_ledger(
    census: &crate::partcensus::PartCensus,
    report: &PartsReport,
    ledger: &Ledger,
    node_faces: &[GlbNode],
    fused_faces: u64,
) -> Result<(), String> {
    use crate::partcensus::RootShape;
    if ledger.entries.len() != census.parts.len() {
        return Err(format!(
            "ledger accounts {} parts, census resolves {}",
            ledger.entries.len(),
            census.parts.len()
        ));
    }
    // The runtime's decomposition must agree with the census's shape.
    match census.shape {
        RootShape::Assembly | RootShape::WeldAssembly => {
            let want = census.shape.as_str();
            if report.root_shape != want {
                return Err(format!(
                    "runtime decomposition is {:?}, census resolves {want:?}",
                    report.root_shape
                ));
            }
            if report.runtime_members != Some(census.parts.len()) {
                return Err(format!(
                    "runtime decomposition has {:?} members, census resolves {}",
                    report.runtime_members,
                    census.parts.len()
                ));
            }
            if census.shape == RootShape::Assembly
                && report.member_faces_extracted.len() != census.parts.len()
            {
                return Err(format!(
                    "runtime extracted {} members' geometry, census resolves {}",
                    report.member_faces_extracted.len(),
                    census.parts.len()
                ));
            }
        }
        RootShape::Boolean | RootShape::Single => {
            if report.root_shape != "single" {
                return Err(format!(
                    "runtime decomposition is {:?}, census resolves {:?} (no decomposition)",
                    report.root_shape,
                    census.shape.as_str()
                ));
            }
        }
    }
    // Per part: identity, fate, and (when preserved) the node it became.
    let mut nodes = node_faces.iter();
    for (i, (part, entry)) in census.parts.iter().zip(ledger.entries.iter()).enumerate() {
        if entry.name != part.name {
            return Err(format!(
                "entry {} is named {:?}, census resolves {:?}",
                i + 1,
                entry.name,
                part.name
            ));
        }
        if entry.source != part.source {
            return Err(format!("entry {:?}: source differs from the census", entry.name));
        }
        if entry.status != part.status {
            return Err(format!(
                "entry {:?}: status differs from the census",
                entry.name
            ));
        }
        match &entry.status {
            // A single-mesh part is in the export too: it is the one
            // node a single-part programme produces.
            PartStatus::Preserved | PartStatus::SingleMesh => {
                if census.shape == RootShape::Assembly {
                    let extracted = report.member_faces_extracted.get(i).copied().unwrap_or(0);
                    let dropped = report
                        .member_degenerate_dropped
                        .get(i)
                        .copied()
                        .unwrap_or(0);
                    if entry.faces.unwrap_or(0) + dropped != extracted {
                        return Err(format!(
                            "entry {:?}: ledger faces {:?} + {dropped} degenerate dropped \
                             != {extracted} faces the runtime extracted",
                            entry.name, entry.faces
                        ));
                    }
                }
                if census.shape == RootShape::Single
                    && entry.faces.unwrap_or(0) + report.result_degenerate_dropped
                        != report.result_faces_extracted
                {
                    return Err(format!(
                        "entry {:?}: ledger faces {:?} + {} degenerate dropped != {} \
                         faces the runtime extracted",
                        entry.name,
                        entry.faces,
                        report.result_degenerate_dropped,
                        report.result_faces_extracted
                    ));
                }
                if entry.faces == Some(0) {
                    if let Some(node) = nodes.clone().next() {
                        if node.name == entry.name {
                            return Err(format!(
                                "entry {:?}: ledger faces 0 but the parts node carries {}",
                                entry.name, node.faces
                            ));
                        }
                    }
                    continue;
                }
                let node = nodes
                    .next()
                    .ok_or_else(|| format!("entry {:?}: preserved but no node remains", entry.name))?;
                if node.name != entry.name {
                    return Err(format!(
                        "entry {:?}: the next parts node is {:?}",
                        entry.name, node.name
                    ));
                }
                if entry.faces != Some(node.faces) {
                    return Err(format!(
                        "entry {:?}: ledger faces {:?}, parts node carries {}",
                        entry.name, entry.faces, node.faces
                    ));
                }
                if census.shape == RootShape::Assembly
                    && report.member_faces_extracted.get(i).copied().unwrap_or(0) == 0
                {
                    return Err(format!(
                        "entry {:?}: the runtime extracted no geometry for a part \
                         whose node carries {} faces",
                        entry.name, node.faces
                    ));
                }
            }
            _ => {
                if entry.faces.is_some() {
                    return Err(format!(
                        "entry {:?}: not preserved but carries a face count",
                        entry.name
                    ));
                }
            }
        }
    }
    match census.shape {
        RootShape::Assembly | RootShape::Single => {
            if nodes.next().is_some() {
                return Err(
                    "the parts export carries nodes the ledger does not account".to_string(),
                );
            }
        }
        RootShape::Boolean | RootShape::WeldAssembly => {
            // The parts export carries exactly one node here: the
            // result itself, accounted by the ledger's result record
            // below — or no node at all, when the result has no faces
            // and the writer dropped it.
            let rest: Vec<_> = nodes.collect();
            if rest.is_empty() {
                if fused_faces != 0 {
                    return Err(
                        "the parts export carries no result node but the fused export has faces"
                            .to_string(),
                    );
                }
            } else {
                if rest.len() != 1 {
                    return Err(format!(
                        "a {} export must carry exactly one result node, found {}",
                        census.shape.as_str(),
                        rest.len()
                    ));
                }
                let want = census.result_name.as_str();
                if rest[0].name != want {
                    return Err(format!(
                        "result node is named {:?}, the census names it {:?}",
                        rest[0].name, want
                    ));
                }
                if rest[0].faces + report.result_degenerate_dropped
                    != report.result_faces_extracted
                {
                    return Err(format!(
                        "result node carries {} faces + {} degenerate dropped, \
                         the runtime extracted {}",
                        rest[0].faces,
                        report.result_degenerate_dropped,
                        report.result_faces_extracted
                    ));
                }
            }
        }
    }
    // Extraction vs export: what the runtime realised and what the
    // fused exporter wrote are two derivations of the same geometry
    // and their face counts must agree exactly.
    match census.shape {
        RootShape::Assembly => {
            let sum: u64 = report.member_faces_extracted.iter().sum();
            if sum != fused_faces {
                return Err(format!(
                    "the runtime extracted {sum} member faces, the fused export carries \
                     {fused_faces}"
                ));
            }
        }
        _ => {
            if report.result_faces_extracted != fused_faces {
                return Err(format!(
                    "the runtime extracted {} result faces, the fused export carries \
                     {fused_faces}",
                    report.result_faces_extracted
                ));
            }
        }
    }
    // The result record: name from the census, faces from the fused GLB.
    let result = ledger
        .result
        .as_ref()
        .ok_or("the ledger carries no result record")?;
    if result.name != census.result_name {
        return Err(format!(
            "result is named {:?}, census resolves {:?}",
            result.name, census.result_name
        ));
    }
    if result.faces != Some(fused_faces) {
        return Err(format!(
            "result faces {:?}, the fused export carries {fused_faces}",
            result.faces
        ));
    }
    Ok(())
}
