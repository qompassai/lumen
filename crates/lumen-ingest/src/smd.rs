//! The SMD native reader (format-ingest plan, Phase 1): a
//! clean-room reader for Source's text interchange format,
//! written from the published format documentation (Valve
//! Developer Wiki, "SMD"). It reads reference and animation
//! SMDs into the retarget core's [`SourceMotion`] seam — the
//! direct path from Crowbar-rung output to a frozen
//! `torogao-motion-clip/2` with no Blender round-trip.
//!
//! Convention sheet (plan §3.3 — claims, each verified by a
//! control in `tests/smd_controls.rs`, not by inspection):
//!
//! - **Units.** SMD carries Source units (1 inch at model
//!   scale); the keys stay in profile units, per the
//!   `SourceMotion` contract — the profile declares
//!   `unit_meters` (0.0254 for ValveBiped).
//! - **Rotations.** Euler triples in **radians**, composed
//!   under the format's fixed convention `R = Rz * Ry * Rx`
//!   ([`EulerOrder::Zyx`] in the core's terms: first-named
//!   axis outermost). The differential gate against the
//!   Blender Source Tools import census is what verifies
//!   this claim; the wave fixture's multi-axis keys make a
//!   wrong order census-visible.
//! - **Frame rate.** SMD carries **no** frame rate and no
//!   loop/sequence metadata — those live in the QC. The
//!   caller declares `frame_time`; the census names that
//!   provenance, and every ingest records the loop-metadata
//!   absence as a named loss (plan §1.2).
//! - **Rest pose.** The profile document is the rest of
//!   record. A reference SMD (one carrying a mesh) has its
//!   bind pose checked against the profile rest; a deviation
//!   beyond the stated bound refuses by name, because the
//!   retarget core computes deltas from the profile rest and
//!   a disagreeing bind pose would bias every delta
//!   silently.
//! - **Unknown nodes.** A node the profile does not declare
//!   is dropped **by name** when it is static across the
//!   whole file (it carries no motion to lose) and refused
//!   **by name** when it is animated — motion we cannot map
//!   is never silently discarded (plan §3.2).

use std::collections::HashMap;

use serde_json::{Value, json};

use lumen_engine::rig::Rig;

use crate::mapping::Mapping;
use crate::math::{EulerOrder, Vec3, q_angle_between_deg};
use crate::motion::{JointChannel, JointKey, RotationKey, SourceMotion};
use crate::profile::Profile;
use crate::retarget::{IngestOutput, IngestRequest, ingest};
use crate::{IngestError, IngestResult};

/// The SMD adapter's identity, pinned into every SMD census
/// document (the core ingest record pins the retarget core;
/// together they satisfy the Decision-7 pin set for an SMD
/// ingest: source file hash, mapping hash, adapter versions).
pub const SMD_ADAPTER_ID: &str = "lumen-ingest-smd/1";

/// The Euler composition order SMD keys declare: the
/// format's fixed convention `R = Rz * Ry * Rx`.
pub const SMD_EULER_ORDER: EulerOrder = EulerOrder::Zyx;

/// Bind-pose agreement bounds for a reference SMD checked
/// against the profile rest (see the module docs).
const REST_TRANSLATION_TOL_UNITS: f64 = 0.01;
const REST_ROTATION_TOL_DEG: f64 = 0.5;

/// Static tolerance for an unknown node's keys: a node whose
/// every key sits within this of its first key (per-component
/// translation, radians of rotation angle) carries no motion.
const STATIC_TRANSLATION_EPS: f64 = 1e-6;
const STATIC_ROTATION_EPS_RAD: f64 = 1e-6;

/// Caller-declared read options. SMD carries no frame rate,
/// so the rate is an input, never a discovery.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmdOptions {
    /// Seconds per source frame (the reciprocal of the rate
    /// the QC declares for this sequence).
    pub frame_time: f64,
}

/// The mesh census of a reference SMD: counted, never
/// carried — a motion clip holds no mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmdMeshCensus {
    /// Triangle count.
    pub triangles: usize,
    /// Vertex-line count.
    pub vertices: usize,
}

/// The vertex-animation census: counted, never carried in
/// Phase 1 (projecting per-vertex deltas onto rig morph
/// targets — the VTA fit — is a later phase; the presence is
/// a named loss on the census, not a silent skip).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SmdVertexAnimationCensus {
    /// `time` block count.
    pub frames: usize,
    /// Vertex key lines across all blocks.
    pub keys: usize,
}

/// A reference SMD's bind pose measured against the profile
/// rest (only present when the file carries a mesh).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SmdRestCheck {
    /// Largest per-joint translation deviation, profile units.
    pub max_translation_deviation: f64,
    /// Largest per-joint rotation deviation, degrees.
    pub max_rotation_deviation_deg: f64,
}

/// The SMD census document (format `lumen-ingest-smd-census/1`):
/// the adapter-side half of the Decision-7 ingest record for
/// an SMD ingest — source file pin, node/frame census, the
/// named losses the format itself imposes.
#[derive(Debug, Clone, PartialEq)]
pub struct SmdCensus {
    /// SHA-256 of the source file's bytes.
    pub source_file_sha256: String,
    /// Source file length in bytes.
    pub source_bytes: usize,
    /// The profile the file was read against.
    pub profile: String,
    /// The caller-declared frame time used, seconds.
    pub frame_time: f64,
    /// Total nodes declared by the file.
    pub nodes_total: usize,
    /// Nodes that are joints of the profile.
    pub nodes_in_profile: usize,
    /// Unknown nodes dropped by name because they are static.
    pub dropped_static_nodes: Vec<String>,
    /// `time` block count.
    pub frame_count: usize,
    /// First `time` value.
    pub frame_first: i64,
    /// Last `time` value.
    pub frame_last: i64,
    /// Bone key lines across all blocks.
    pub skeleton_keys: usize,
    /// Mesh census, when the file is a reference SMD.
    pub mesh: Option<SmdMeshCensus>,
    /// Vertex-animation census, when present.
    pub vertex_animation: Option<SmdVertexAnimationCensus>,
    /// Bind-pose check, when the file carries a mesh.
    pub rest_check: Option<SmdRestCheck>,
    /// Named losses (format-imposed classes).
    pub losses: Vec<String>,
}

impl SmdCensus {
    /// The census as a JSON document.
    pub fn to_value(&self) -> Value {
        json!({
            "format": "lumen-ingest-smd-census/1",
            "adapter": SMD_ADAPTER_ID,
            "source_file_sha256": self.source_file_sha256,
            "source_bytes": self.source_bytes,
            "profile": self.profile,
            "frame_time": self.frame_time,
            "frame_time_source": "caller-declared; SMD carries no frame rate (the QC declares it)",
            "nodes_total": self.nodes_total,
            "nodes_in_profile": self.nodes_in_profile,
            "dropped_static_nodes": self.dropped_static_nodes,
            "frame_count": self.frame_count,
            "frame_first": self.frame_first,
            "frame_last": self.frame_last,
            "skeleton_keys": self.skeleton_keys,
            "mesh": self.mesh.map(|m| json!({
                "triangles": m.triangles, "vertices": m.vertices,
            })),
            "vertex_animation": self.vertex_animation.map(|v| json!({
                "frames": v.frames, "keys": v.keys,
            })),
            "rest_check": self.rest_check.map(|r| json!({
                "max_translation_deviation_units": r.max_translation_deviation,
                "max_rotation_deviation_deg": r.max_rotation_deviation_deg,
            })),
            "losses": self.losses,
        })
    }
}

/// A completed read: the source motion for the retarget
/// core, plus the census.
#[derive(Debug, Clone, PartialEq)]
pub struct SmdRead {
    /// The motion in profile space.
    pub motion: SourceMotion,
    /// The census document data.
    pub census: SmdCensus,
}

// ---------------------------------------------------------------------
// Parsing (structure only; semantics live in `read_smd`)
// ---------------------------------------------------------------------

struct NodeDef {
    id: i64,
    name: String,
    parent_id: i64,
}

#[derive(Clone, Copy)]
struct BoneKey {
    pos: Vec3,
    rot: [f64; 3],
}

struct Parsed {
    nodes: Vec<NodeDef>,
    /// (time, per-node keys by node index) blocks, in order.
    frames: Vec<(i64, HashMap<usize, BoneKey>)>,
    mesh: Option<SmdMeshCensus>,
    vertex_animation: Option<SmdVertexAnimationCensus>,
}

fn format_error(message: impl Into<String>) -> IngestError {
    IngestError::new("LMN-ING-SMD-FORMAT", message)
}

fn parse_f64(token: &str, what: &str) -> IngestResult<f64> {
    let value: f64 = token
        .parse()
        .map_err(|_| format_error(format!("{what}: {token:?} is not a number")))?;
    if !value.is_finite() {
        return Err(format_error(format!("{what}: {token:?} is not finite")));
    }
    Ok(value)
}

fn parse_i64(token: &str, what: &str) -> IngestResult<i64> {
    token
        .parse()
        .map_err(|_| format_error(format!("{what}: {token:?} is not an integer")))
}

/// Parses a `nodes` line: `id "name" parent`.
fn parse_node_line(line: &str) -> IngestResult<NodeDef> {
    let (id_token, rest) = line
        .split_once(char::is_whitespace)
        .ok_or_else(|| format_error(format!("nodes line {line:?} has no name")))?;
    let id = parse_i64(id_token.trim(), "node id")?;
    let rest = rest.trim();
    let quoted = rest
        .strip_prefix('"')
        .ok_or_else(|| format_error(format!("nodes line {line:?} has an unquoted name")))?;
    let (name, after) = quoted
        .split_once('"')
        .ok_or_else(|| format_error(format!("nodes line {line:?} has an unterminated name")))?;
    let parent_id = parse_i64(after.trim(), "node parent")?;
    Ok(NodeDef {
        id,
        name: name.to_string(),
        parent_id,
    })
}

fn parse_smd(bytes: &[u8]) -> IngestResult<Parsed> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| format_error("SMD is not valid UTF-8 text"))?;
    // Content lines: trimmed, blanks and `//` comments gone.
    let lines: Vec<&str> = text
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with("//"))
        .collect();
    let mut pos = 0usize;
    let next = |pos: &mut usize| -> Option<&str> {
        let line = lines.get(*pos).copied();
        if line.is_some() {
            *pos += 1;
        }
        line
    };

    let header = next(&mut pos).ok_or_else(|| format_error("empty SMD: no version line"))?;
    let header_tokens: Vec<&str> = header.split_whitespace().collect();
    if header_tokens.len() != 2 || header_tokens[0] != "version" || header_tokens[1] != "1" {
        return Err(format_error(format!(
            "expected 'version 1', found {header:?}"
        )));
    }

    let mut parsed = Parsed {
        nodes: Vec::new(),
        frames: Vec::new(),
        mesh: None,
        vertex_animation: None,
    };
    let mut saw_nodes = false;
    let mut saw_skeleton = false;

    while let Some(section) = next(&mut pos) {
        match section {
            "nodes" => {
                if saw_nodes {
                    return Err(format_error("duplicate 'nodes' section"));
                }
                saw_nodes = true;
                loop {
                    let line = next(&mut pos)
                        .ok_or_else(|| format_error("'nodes' section has no 'end'"))?;
                    if line == "end" {
                        break;
                    }
                    parsed.nodes.push(parse_node_line(line)?);
                }
            }
            "skeleton" => {
                if saw_skeleton {
                    return Err(format_error("duplicate 'skeleton' section"));
                }
                saw_skeleton = true;
                let mut current: Option<(i64, HashMap<usize, BoneKey>)> = None;
                loop {
                    let line = next(&mut pos)
                        .ok_or_else(|| format_error("'skeleton' section has no 'end'"))?;
                    if line == "end" {
                        break;
                    }
                    if let Some(rest) = line.strip_prefix("time") {
                        if let Some(block) = current.take() {
                            parsed.frames.push(block);
                        }
                        let time = parse_i64(rest.trim(), "skeleton time")?;
                        if time < 0 {
                            return Err(format_error(format!("skeleton time {time} is negative")));
                        }
                        if let Some((prev, _)) = parsed.frames.last()
                            && time <= *prev
                        {
                            return Err(format_error(format!(
                                "skeleton time {time} does not increase past {prev}"
                            )));
                        }
                        current = Some((time, HashMap::new()));
                        continue;
                    }
                    let block = current.as_mut().ok_or_else(|| {
                        format_error(format!("skeleton bone line {line:?} before any 'time'"))
                    })?;
                    let tokens: Vec<&str> = line.split_whitespace().collect();
                    if tokens.len() != 7 {
                        return Err(format_error(format!(
                            "skeleton bone line {line:?} has {} fields, expected 7",
                            tokens.len()
                        )));
                    }
                    let node_id = parse_i64(tokens[0], "skeleton bone id")?;
                    let node_index = parsed
                        .nodes
                        .iter()
                        .position(|n| n.id == node_id)
                        .ok_or_else(|| {
                            format_error(format!(
                                "skeleton names bone id {node_id}, which 'nodes' does not declare"
                            ))
                        })?;
                    let mut values = [0.0f64; 6];
                    for (i, token) in tokens[1..].iter().enumerate() {
                        values[i] = parse_f64(token, "skeleton bone value")?;
                    }
                    block.1.insert(
                        node_index,
                        BoneKey {
                            pos: [values[0], values[1], values[2]],
                            rot: [values[3], values[4], values[5]],
                        },
                    );
                }
                if let Some(block) = current.take() {
                    parsed.frames.push(block);
                }
            }
            "triangles" => {
                if parsed.mesh.is_some() {
                    return Err(format_error("duplicate 'triangles' section"));
                }
                let mut census = SmdMeshCensus {
                    triangles: 0,
                    vertices: 0,
                };
                // State: a material line opens a triangle; the
                // next three vertex lines close it.
                let mut vertex_in_triangle = 0usize;
                loop {
                    let line = next(&mut pos)
                        .ok_or_else(|| format_error("'triangles' section has no 'end'"))?;
                    if line == "end" {
                        break;
                    }
                    let tokens: Vec<&str> = line.split_whitespace().collect();
                    if vertex_in_triangle == 0 && (tokens.len() == 1 || line.starts_with('"')) {
                        // Material line.
                        continue;
                    }
                    if tokens.len() < 9 {
                        return Err(format_error(format!(
                            "triangle vertex line {line:?} has {} fields, expected at least 9",
                            tokens.len()
                        )));
                    }
                    parse_i64(tokens[0], "triangle vertex parent")?;
                    for token in &tokens[1..9] {
                        parse_f64(token, "triangle vertex value")?;
                    }
                    if tokens.len() > 9 {
                        let links = parse_i64(tokens[9], "triangle vertex link count")?;
                        if links < 0 || tokens.len() != 10 + 2 * (links as usize) {
                            return Err(format_error(format!(
                                "triangle vertex line {line:?} declares {links} links but has {} fields",
                                tokens.len()
                            )));
                        }
                    }
                    census.vertices += 1;
                    vertex_in_triangle += 1;
                    if vertex_in_triangle == 3 {
                        census.triangles += 1;
                        vertex_in_triangle = 0;
                    }
                }
                if vertex_in_triangle != 0 {
                    return Err(format_error(
                        "'triangles' ends mid-triangle (vertex count not a multiple of 3)",
                    ));
                }
                parsed.mesh = Some(census);
            }
            "vertexanimation" => {
                if parsed.vertex_animation.is_some() {
                    return Err(format_error("duplicate 'vertexanimation' section"));
                }
                let mut census = SmdVertexAnimationCensus { frames: 0, keys: 0 };
                let mut in_block = false;
                loop {
                    let line = next(&mut pos)
                        .ok_or_else(|| format_error("'vertexanimation' section has no 'end'"))?;
                    if line == "end" {
                        break;
                    }
                    if let Some(rest) = line.strip_prefix("time") {
                        parse_i64(rest.trim(), "vertexanimation time")?;
                        census.frames += 1;
                        in_block = true;
                        continue;
                    }
                    if !in_block {
                        return Err(format_error(format!(
                            "vertexanimation key line {line:?} before any 'time'"
                        )));
                    }
                    let tokens: Vec<&str> = line.split_whitespace().collect();
                    if tokens.len() != 7 {
                        return Err(format_error(format!(
                            "vertexanimation key line {line:?} has {} fields, expected 7",
                            tokens.len()
                        )));
                    }
                    parse_i64(tokens[0], "vertexanimation vertex id")?;
                    for token in &tokens[1..] {
                        parse_f64(token, "vertexanimation value")?;
                    }
                    census.keys += 1;
                }
                parsed.vertex_animation = Some(census);
            }
            other => {
                return Err(format_error(format!(
                    "unknown section {other:?}; expected nodes, skeleton, triangles, or vertexanimation"
                )));
            }
        }
    }

    if !saw_nodes || parsed.nodes.is_empty() {
        return Err(format_error("SMD declares no nodes"));
    }
    if !saw_skeleton || parsed.frames.is_empty() {
        return Err(format_error("SMD declares no skeleton frames"));
    }
    Ok(parsed)
}

// ---------------------------------------------------------------------
// Semantics: parsed file -> SourceMotion + census
// ---------------------------------------------------------------------

/// Reads an SMD file into the retarget core's source-motion
/// seam, against `profile`. See the module docs for the
/// convention sheet and the refusal rules.
pub fn read_smd(bytes: &[u8], profile: &Profile, options: &SmdOptions) -> IngestResult<SmdRead> {
    if !(options.frame_time.is_finite() && options.frame_time > 0.0) {
        return Err(IngestError::new(
            "LMN-ING-SMD-FRAME",
            format!(
                "declared frame_time {} is not a positive finite number; SMD carries no frame rate, so the caller must declare one",
                options.frame_time
            ),
        ));
    }
    let parsed = parse_smd(bytes)?;

    // Node-table integrity: unique ids, existing parents, no
    // cycles (the retarget core walks these chains).
    let mut index_by_id: HashMap<i64, usize> = HashMap::new();
    for (index, node) in parsed.nodes.iter().enumerate() {
        if index_by_id.insert(node.id, index).is_some() {
            return Err(format_error(format!(
                "node id {} is declared twice",
                node.id
            )));
        }
    }
    for node in &parsed.nodes {
        if node.parent_id == -1 {
            continue;
        }
        if !index_by_id.contains_key(&node.parent_id) {
            return Err(format_error(format!(
                "node {:?} names parent id {}, which 'nodes' does not declare",
                node.name, node.parent_id
            )));
        }
        let mut depth = 0usize;
        let mut cursor = node;
        while cursor.parent_id != -1 {
            depth += 1;
            if depth > parsed.nodes.len() {
                return Err(format_error(format!(
                    "node {:?} has a cyclic parent chain",
                    node.name
                )));
            }
            cursor = &parsed.nodes[index_by_id[&cursor.parent_id]];
        }
    }

    // Per-node key series, in file order.
    let mut series: Vec<Vec<(i64, BoneKey)>> = vec![Vec::new(); parsed.nodes.len()];
    let mut skeleton_keys = 0usize;
    for (time, block) in &parsed.frames {
        for (node_index, key) in block {
            series[*node_index].push((*time, *key));
            skeleton_keys += 1;
        }
    }

    let mut channels: Vec<JointChannel> = Vec::new();
    let mut dropped_static_nodes: Vec<String> = Vec::new();
    let mut nodes_in_profile = 0usize;
    for (node_index, node) in parsed.nodes.iter().enumerate() {
        let keys = &series[node_index];
        if profile.joint_index(&node.name).is_some() {
            nodes_in_profile += 1;
            if !keys.is_empty() {
                channels.push(JointChannel {
                    joint: node.name.clone(),
                    keys: keys
                        .iter()
                        .map(|(frame, key)| JointKey {
                            frame: *frame,
                            translation: Some(key.pos),
                            rotation: Some(RotationKey::Euler {
                                angles: key.rot,
                                order: SMD_EULER_ORDER,
                                degrees: false,
                            }),
                        })
                        .collect(),
                });
            }
            continue;
        }
        // Unknown node: static drops by name, animated refuses
        // by name (module docs).
        let animated = match keys.split_first() {
            None => false,
            Some(((_, first), _)) => keys.iter().skip(1).any(|(_, key)| {
                (0..3).any(|axis| (key.pos[axis] - first.pos[axis]).abs() > STATIC_TRANSLATION_EPS)
                    || q_angle_between_deg(
                        RotationKey::Euler {
                            angles: key.rot,
                            order: SMD_EULER_ORDER,
                            degrees: false,
                        }
                        .to_quat(),
                        RotationKey::Euler {
                            angles: first.rot,
                            order: SMD_EULER_ORDER,
                            degrees: false,
                        }
                        .to_quat(),
                    ) > STATIC_ROTATION_EPS_RAD.to_degrees()
            }),
        };
        if animated {
            return Err(IngestError::new(
                "LMN-ING-SMD-UNKNOWN-NODE",
                format!(
                    "node {:?} is not a joint of profile {} but carries motion ({} keys); refusing rather than discarding motion we cannot map",
                    node.name,
                    profile.name,
                    keys.len()
                ),
            ));
        }
        dropped_static_nodes.push(node.name.clone());
    }

    // Bind-pose check for reference SMDs (module docs).
    let rest_check = match parsed.mesh {
        None => None,
        Some(_) => {
            let mut check = SmdRestCheck {
                max_translation_deviation: 0.0,
                max_rotation_deviation_deg: 0.0,
            };
            let mut worst: Option<(&str, f64, f64)> = None;
            if let Some((_, first_block)) = parsed.frames.first() {
                for (node_index, node) in parsed.nodes.iter().enumerate() {
                    let Some(joint_index) = profile.joint_index(&node.name) else {
                        continue;
                    };
                    let Some(key) = first_block.get(&node_index) else {
                        continue;
                    };
                    let joint = &profile.joints[joint_index];
                    let translation_dev = {
                        let d = [
                            key.pos[0] - joint.rest_offset[0],
                            key.pos[1] - joint.rest_offset[1],
                            key.pos[2] - joint.rest_offset[2],
                        ];
                        (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt()
                    };
                    let rotation_dev = q_angle_between_deg(
                        RotationKey::Euler {
                            angles: key.rot,
                            order: SMD_EULER_ORDER,
                            degrees: false,
                        }
                        .to_quat(),
                        joint.rest_rotation,
                    );
                    check.max_translation_deviation =
                        check.max_translation_deviation.max(translation_dev);
                    check.max_rotation_deviation_deg =
                        check.max_rotation_deviation_deg.max(rotation_dev);
                    let severity = translation_dev / REST_TRANSLATION_TOL_UNITS
                        + rotation_dev / REST_ROTATION_TOL_DEG;
                    if worst.is_none_or(|(_, t, r)| {
                        severity > t / REST_TRANSLATION_TOL_UNITS + r / REST_ROTATION_TOL_DEG
                    }) {
                        worst = Some((node.name.as_str(), translation_dev, rotation_dev));
                    }
                }
            }
            if check.max_translation_deviation > REST_TRANSLATION_TOL_UNITS
                || check.max_rotation_deviation_deg > REST_ROTATION_TOL_DEG
            {
                let (name, t, r) = worst.unwrap_or(("", 0.0, 0.0));
                return Err(IngestError::new(
                    "LMN-ING-SMD-REST",
                    format!(
                        "reference bind pose disagrees with the {} profile rest (worst joint {name:?}: {t:.4} units, {r:.3} deg; bounds {REST_TRANSLATION_TOL_UNITS} units, {REST_ROTATION_TOL_DEG} deg); retarget deltas are computed from the profile rest, so ingesting would bias every delta",
                        profile.name
                    ),
                ));
            }
            Some(check)
        }
    };

    let mut losses = vec![
        "loop_metadata_absent: SMD carries no loop or sequence metadata (it lives in the QC) and no QC was supplied; the frozen clip is loop-unknown"
            .to_string(),
    ];
    if let Some(mesh) = parsed.mesh {
        losses.push(format!(
            "mesh_not_carried: reference mesh censused ({} triangles, {} vertices); a motion clip carries no mesh",
            mesh.triangles, mesh.vertices
        ));
    }
    if let Some(va) = parsed.vertex_animation {
        losses.push(format!(
            "vertexanimation_not_carried: {} frames, {} vertex keys censused; projecting per-vertex deltas onto rig morph targets (the VTA fit) is a later phase",
            va.frames, va.keys
        ));
    }

    let census = SmdCensus {
        source_file_sha256: lumen_engine::canonical::sha256_hex(bytes),
        source_bytes: bytes.len(),
        profile: profile.name.clone(),
        frame_time: options.frame_time,
        nodes_total: parsed.nodes.len(),
        nodes_in_profile,
        dropped_static_nodes,
        frame_count: parsed.frames.len(),
        frame_first: parsed.frames.first().map(|(t, _)| *t).unwrap_or(0),
        frame_last: parsed.frames.last().map(|(t, _)| *t).unwrap_or(0),
        skeleton_keys,
        mesh: parsed.mesh,
        vertex_animation: parsed.vertex_animation,
        rest_check,
        losses,
    };
    let motion = SourceMotion {
        profile: profile.name.clone(),
        frame_time: options.frame_time,
        joints: channels,
        morphs: Vec::new(),
    };
    Ok(SmdRead { motion, census })
}

/// One SMD ingest end to end: read, then retarget through
/// the Phase 0 core. Returns the core's ingest output (frozen
/// clip + Decision-7 record) and the SMD census.
#[allow(clippy::too_many_arguments)]
pub fn ingest_smd(
    bytes: &[u8],
    profile: &Profile,
    mapping: &Mapping,
    rig: &Rig,
    rig_document: &Value,
    options: &SmdOptions,
    request: &IngestRequest,
) -> IngestResult<(IngestOutput, SmdCensus)> {
    let read = read_smd(bytes, profile, options)?;
    let output = ingest(profile, mapping, rig, rig_document, &read.motion, request)?;
    Ok((output, read.census))
}
