//! The `lumen-rig/1` record builder: a Stage 1 GLB lowered to
//! the engine session's rig document. See the module docs in
//! `mod.rs`.
//!
//! The lowering follows the Owner's G-1 rulings (2026-12-01,
//! adopting the F20 proposal in the skill-card audit record):
//!
//! 1. **Nodes are the skin joints only** — mesh and scene nodes
//!    never become rig nodes. A joint's rig parent is its nearest
//!    joint ancestor in the GLB hierarchy; its rest transform is
//!    the GLB world transform re-expressed relative to that
//!    parent (intermediate non-joint transforms compose in), so
//!    the rig's rest pose is the GLB's rest pose.
//! 2. **Morph identity.** GLB target names are per-mesh; the
//!    flattened rig ids are unique per rig and owned by exactly
//!    one node. A name that is empty is synthesised as
//!    `morph_<mesh>_<target>`; a name already claimed by an
//!    earlier mesh, or longer than the rig id cap, is qualified
//!    as `<mesh label>#<name>` (the mesh label is the mesh's
//!    `name`, or `mesh<index>` when unnamed), truncated to the
//!    cap with the qualifier preserved, and a `#<n>` counter is
//!    appended if the qualified form still collides.
//!    PMX-import/1 exception (cure, 2026-12-01): a GLB whose
//!    skin extras carry `pmx_provenance` is a `pmx_convert`
//!    output, and a PMX morph is one model-global channel by
//!    format definition — the converter repeats the full morph
//!    set on every mesh. Those channels merge by target name
//!    (the first carrier in file order owns the merged
//!    channel); the per-mesh qualification above governs every
//!    other GLB, where a repeated name is a distinct channel.
//! 3. **Face flag.** A morph whose GLB target name carries the
//!    `Fac_` prefix is declared a face channel; no other morph
//!    is.
//! 4. **Parameters.** Exactly one parameter is synthesised per
//!    morph: id = the morph's rig id, default `[0, 0]`, bound
//!    `{field: morph, morph: <id>}` — so every bridged morph is
//!    driveable through the session's parameter surface.
//! 5. **Ceiling.** A GLB flattening to more than
//!    [`MORPHS_MAX`] morph channels is refused whole with a
//!    typed [`FactoryError::MorphCeiling`] naming the cap and
//!    the count — never silently selected or truncated.
//! 6. **Rig name.** The caller supplies it; the CLI takes the
//!    GLB's file stem ([`rig_name_for_path`]).
//!
//! Morph ownership: a mesh's channels are owned by the node
//! that carries the mesh when that node is a joint; otherwise
//! by the root joint of the skin the carrying node references;
//! otherwise by the nearest joint ancestor; otherwise by the
//! first root joint. Determinism: every iteration is over GLB
//! file order, sets are membership-only, and the record
//! serializes from ordered structs — the same GLB always yields
//! byte-identical JSON.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use serde::Serialize;
use serde_json::Value;

use crate::FactoryError;
use crate::gltf::parse_glb_parts;

/// The output format stamp (mirrors `lumen_engine::RIG_FORMAT`).
pub const RIG_SCHEMA: &str = "lumen-rig/1";
/// Maximum morph channels in one rig (mirrors `MORPHS_MAX` in
/// the engine's rig loader).
pub const MORPHS_MAX: usize = 128;
/// Maximum nodes in one rig (mirrors `NODES_MAX`).
pub const NODES_MAX: usize = 1024;
/// Maximum id length in bytes (mirrors `ID_BYTES_MAX`).
pub const ID_BYTES_MAX: usize = 64;
/// Maximum rig name length in bytes (mirrors the loader's
/// name cap).
pub const NAME_BYTES_MAX: usize = 128;
/// Maximum absolute rest-transform component magnitude the
/// loader admits.
const COORD_MAGNITUDE_MAX: f64 = 1e6;
/// A morph target name with this prefix is a face channel
/// (ruling 3).
const FACE_PREFIX: &str = "Fac_";

/// One rig node in the emitted document.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RigNode {
    /// Node id (unique per rig, at most [`ID_BYTES_MAX`] bytes).
    pub id: String,
    /// Parent node id, or `null` for a root.
    pub parent: Option<String>,
    /// Rest translation relative to the rig parent.
    pub translation: [f32; 3],
    /// Rest rotation as a unit quaternion `[x, y, z, w]`.
    pub rotation: [f32; 4],
    /// Rest scale.
    pub scale: [f32; 3],
}

/// One morph channel in the emitted document.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RigMorph {
    /// Morph id (unique per rig).
    pub id: String,
    /// Owning node id.
    pub node: String,
    /// Declared face channel (ruling 3).
    pub face: bool,
}

/// A parameter binding to a morph channel.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RigBind {
    /// Always `"morph"` for a synthesised parameter.
    pub field: String,
    /// The bound morph's rig id.
    pub morph: String,
}

/// One synthesised parameter (ruling 4).
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RigParameter {
    /// Parameter id (= the morph's rig id).
    pub id: String,
    /// Rest value, always `[0, 0]`.
    pub default: [f32; 2],
    /// The morph binding.
    pub bind: RigBind,
}

/// A sprite binding. The bridge emits none; the type exists so
/// the document shape is fixed.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RigSprite {
    /// Node id.
    pub node: String,
    /// Atlas path.
    pub atlas: String,
    /// Cell-selecting parameter id.
    pub cell_parameter: String,
    /// Cell count.
    pub cells: u32,
}

/// The `lumen-rig/1` document the bridge emits.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct RigRecord {
    /// Format stamp, always [`RIG_SCHEMA`].
    pub format: String,
    /// Rig name (ruling 6: the GLB's file stem at the CLI).
    pub name: String,
    /// Rig nodes in parent-before-child order (ruling 1).
    pub nodes: Vec<RigNode>,
    /// Morph channels in GLB mesh/target order (rulings 2, 3).
    pub morphs: Vec<RigMorph>,
    /// One parameter per morph (ruling 4).
    pub parameters: Vec<RigParameter>,
    /// Sprite bindings; always empty from the bridge.
    pub sprites: Vec<RigSprite>,
}

impl RigRecord {
    /// Serializes the record to its deterministic JSON form.
    pub fn to_json(&self) -> String {
        serde_json::to_string(self).expect("rig record always serializes")
    }
}

/// The rig name for a GLB path (ruling 6): its file stem.
/// Refuses a stem that is missing, not UTF-8, empty, or over
/// the loader's name cap.
pub fn rig_name_for_path(path: &Path) -> Result<String, FactoryError> {
    let stem = path
        .file_stem()
        .and_then(|stem| stem.to_str())
        .ok_or_else(|| FactoryError::BadParam(format!("path {path:?} has no usable file stem")))?;
    validate_rig_name(stem)?;
    Ok(stem.to_string())
}

fn validate_rig_name(name: &str) -> Result<(), FactoryError> {
    if name.is_empty() {
        return Err(FactoryError::BadParam("rig name is empty".to_string()));
    }
    if name.len() > NAME_BYTES_MAX {
        return Err(FactoryError::BadParam(format!(
            "rig name is {} bytes, over the {NAME_BYTES_MAX} byte limit",
            name.len()
        )));
    }
    Ok(())
}

fn invalid(message: impl Into<String>) -> FactoryError {
    FactoryError::InvalidGlb(message.into())
}

// ---------------------------------------------------------------------
// Small deterministic id discipline (ruling 2)
// ---------------------------------------------------------------------

/// Truncates to at most `max` bytes on a char boundary.
fn truncate_bytes(text: &str, max: usize) -> String {
    if text.len() <= max {
        return text.to_string();
    }
    let mut end = max;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    text[..end].to_string()
}

/// Appends `suffix` to `base`, truncating the base so the
/// result fits the id cap with the suffix intact.
fn with_suffix(base: &str, suffix: &str) -> String {
    if base.len() + suffix.len() <= ID_BYTES_MAX {
        return format!("{base}{suffix}");
    }
    let keep = ID_BYTES_MAX.saturating_sub(suffix.len());
    format!("{}{}", truncate_bytes(base, keep), suffix)
}

/// Claims a unique rig id. Candidate order: the wanted id
/// itself (when within the cap), then the qualified alternate,
/// then the alternate with a `#<n>` counter. Deterministic:
/// the caller iterates in file order and the set is only ever
/// tested for membership.
fn claim_id(want: &str, alternate: &str, used: &mut HashSet<String>) -> String {
    if want.len() <= ID_BYTES_MAX && !used.contains(want) {
        used.insert(want.to_string());
        return want.to_string();
    }
    if alternate.len() <= ID_BYTES_MAX && alternate != want && !used.contains(alternate) {
        used.insert(alternate.to_string());
        return alternate.to_string();
    }
    let mut counter = 2usize;
    loop {
        let candidate = with_suffix(alternate, &format!("#{counter}"));
        if !used.contains(&candidate) {
            used.insert(candidate.clone());
            return candidate;
        }
        counter += 1;
    }
}

// ---------------------------------------------------------------------
// Matrix machinery (f64, column-major, glTF convention)
// ---------------------------------------------------------------------

type Mat4 = [f64; 16];

fn mat_mul(a: &Mat4, b: &Mat4) -> Mat4 {
    let mut out = [0.0f64; 16];
    for col in 0..4 {
        for row in 0..4 {
            let mut sum = 0.0;
            for k in 0..4 {
                sum += a[k * 4 + row] * b[col * 4 + k];
            }
            out[col * 4 + row] = sum;
        }
    }
    out
}

/// Inverts an affine matrix (`[A t; 0 1]`). `None` when the
/// linear part is singular.
fn mat_invert_affine(m: &Mat4) -> Option<Mat4> {
    let a = m[0];
    let b = m[4];
    let c = m[8];
    let d = m[1];
    let e = m[5];
    let f = m[9];
    let g = m[2];
    let h = m[6];
    let i = m[10];
    let det = a * (e * i - f * h) - b * (d * i - f * g) + c * (d * h - e * g);
    if !det.is_finite() || det.abs() < 1e-12 {
        return None;
    }
    let inv_det = 1.0 / det;
    // Elements of A^-1 by (row, col), placed explicitly to
    // avoid transposition mistakes.
    let r00 = (e * i - f * h) * inv_det;
    let r01 = (c * h - b * i) * inv_det;
    let r02 = (b * f - c * e) * inv_det;
    let r10 = (f * g - d * i) * inv_det;
    let r11 = (a * i - c * g) * inv_det;
    let r12 = (c * d - a * f) * inv_det;
    let r20 = (d * h - e * g) * inv_det;
    let r21 = (b * g - a * h) * inv_det;
    let r22 = (a * e - b * d) * inv_det;
    let t = [m[12], m[13], m[14]];
    let it = [
        -(r00 * t[0] + r01 * t[1] + r02 * t[2]),
        -(r10 * t[0] + r11 * t[1] + r12 * t[2]),
        -(r20 * t[0] + r21 * t[1] + r22 * t[2]),
    ];
    Some([
        r00, r10, r20, 0.0, //
        r01, r11, r21, 0.0, //
        r02, r12, r22, 0.0, //
        it[0], it[1], it[2], 1.0,
    ])
}

fn mat_from_trs(t: [f64; 3], q: [f64; 4], s: [f64; 3]) -> Mat4 {
    let [x, y, z, w] = q;
    let r00 = 1.0 - 2.0 * (y * y + z * z);
    let r01 = 2.0 * (x * y - z * w);
    let r02 = 2.0 * (x * z + y * w);
    let r10 = 2.0 * (x * y + z * w);
    let r11 = 1.0 - 2.0 * (x * x + z * z);
    let r12 = 2.0 * (y * z - x * w);
    let r20 = 2.0 * (x * z - y * w);
    let r21 = 2.0 * (y * z + x * w);
    let r22 = 1.0 - 2.0 * (x * x + y * y);
    [
        r00 * s[0],
        r10 * s[0],
        r20 * s[0],
        0.0,
        r01 * s[1],
        r11 * s[1],
        r21 * s[1],
        0.0,
        r02 * s[2],
        r12 * s[2],
        r22 * s[2],
        0.0,
        t[0],
        t[1],
        t[2],
        1.0,
    ]
}

/// Decomposes an affine matrix into translation, unit
/// quaternion (canonical sign), and scale. Fails on a singular
/// linear part. The caller checks the recomposition for shear.
fn mat_decompose(m: &Mat4) -> Option<([f64; 3], [f64; 4], [f64; 3])> {
    let t = [m[12], m[13], m[14]];
    let col = |c: usize| [m[c * 4], m[c * 4 + 1], m[c * 4 + 2]];
    let len = |v: [f64; 3]| (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    let mut s = [len(col(0)), len(col(1)), len(col(2))];
    if s.iter().any(|v| *v < 1e-12 || !v.is_finite()) {
        return None;
    }
    // Negative determinant: fold the reflection into x scale.
    let c0 = col(0);
    let c1 = col(1);
    let c2 = col(2);
    let det = c0[0] * (c1[1] * c2[2] - c1[2] * c2[1]) - c0[1] * (c1[0] * c2[2] - c1[2] * c2[0])
        + c0[2] * (c1[0] * c2[1] - c1[1] * c2[0]);
    if det < 0.0 {
        s[0] = -s[0];
    }
    let r = |row: usize, c: usize| m[c * 4 + row] / s[c];
    let (r00, r01, r02) = (r(0, 0), r(0, 1), r(0, 2));
    let (r10, r11, r12) = (r(1, 0), r(1, 1), r(1, 2));
    let (r20, r21, r22) = (r(2, 0), r(2, 1), r(2, 2));
    let trace = r00 + r11 + r22;
    let mut q = if trace > 0.0 {
        let f = (trace + 1.0).sqrt() * 2.0;
        [(r21 - r12) / f, (r02 - r20) / f, (r10 - r01) / f, 0.25 * f]
    } else if r00 > r11 && r00 > r22 {
        let f = (1.0 + r00 - r11 - r22).sqrt() * 2.0;
        [0.25 * f, (r01 + r10) / f, (r02 + r20) / f, (r21 - r12) / f]
    } else if r11 > r22 {
        let f = (1.0 + r11 - r00 - r22).sqrt() * 2.0;
        [(r01 + r10) / f, 0.25 * f, (r12 + r21) / f, (r02 - r20) / f]
    } else {
        let f = (1.0 + r22 - r00 - r11).sqrt() * 2.0;
        [(r02 + r20) / f, (r12 + r21) / f, 0.25 * f, (r10 - r01) / f]
    };
    let norm = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if norm < 1e-12 || !norm.is_finite() {
        return None;
    }
    for component in q.iter_mut() {
        *component /= norm;
    }
    // Canonical sign: w positive; when w == 0, the first
    // non-zero of (x, y, z) is positive. q and -q are the same
    // rotation; one spelling keeps the output deterministic.
    let flip = q[3] < 0.0
        || (q[3] == 0.0
            && (q[0] < 0.0 || (q[0] == 0.0 && (q[1] < 0.0 || (q[1] == 0.0 && q[2] < 0.0)))));
    if flip {
        for component in q.iter_mut() {
            *component = -*component;
        }
    }
    Some((t, q, s))
}

// ---------------------------------------------------------------------
// GLB document reading
// ---------------------------------------------------------------------

fn number_array<const N: usize>(
    value: Option<&Value>,
    default: [f64; N],
    context: &str,
) -> Result<[f64; N], FactoryError> {
    match value {
        None => Ok(default),
        Some(Value::Array(items)) if items.len() == N => {
            let mut out = [0.0f64; N];
            for (slot, item) in out.iter_mut().zip(items.iter()) {
                let number = item
                    .as_f64()
                    .ok_or_else(|| invalid(format!("{context} carries a non-number component")))?;
                if !number.is_finite() {
                    return Err(invalid(format!("{context} carries a non-finite component")));
                }
                *slot = number;
            }
            Ok(out)
        }
        Some(_) => Err(invalid(format!("{context} is not an array of {N} numbers"))),
    }
}

fn index_array(value: Option<&Value>, context: &str) -> Result<Vec<usize>, FactoryError> {
    match value {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                let index = item
                    .as_u64()
                    .ok_or_else(|| invalid(format!("{context} carries a non-index entry")))?;
                out.push(
                    usize::try_from(index)
                        .map_err(|_| invalid(format!("{context} carries an out-of-range index")))?,
                );
            }
            Ok(out)
        }
        Some(_) => Err(invalid(format!("{context} is not an array"))),
    }
}

fn node_local_matrix(node: &Value, index: usize) -> Result<Mat4, FactoryError> {
    let context = format!("node {index}");
    if let Some(matrix) = node.get("matrix") {
        let flat = number_array::<16>(Some(matrix), [0.0; 16], &format!("{context} matrix"))?;
        // The bridge composes affine transforms only; a
        // projective last row has no TRS reading.
        if (flat[3] - 0.0).abs() > 1e-9
            || (flat[7] - 0.0).abs() > 1e-9
            || (flat[11] - 0.0).abs() > 1e-9
            || (flat[15] - 1.0).abs() > 1e-9
        {
            return Err(invalid(format!(
                "{context} matrix is not affine (last row is not 0,0,0,1)"
            )));
        }
        return Ok(flat);
    }
    let translation = number_array::<3>(
        node.get("translation"),
        [0.0, 0.0, 0.0],
        &format!("{context} translation"),
    )?;
    let mut rotation = number_array::<4>(
        node.get("rotation"),
        [0.0, 0.0, 0.0, 1.0],
        &format!("{context} rotation"),
    )?;
    let norm = (rotation[0] * rotation[0]
        + rotation[1] * rotation[1]
        + rotation[2] * rotation[2]
        + rotation[3] * rotation[3])
        .sqrt();
    if norm < 1e-12 {
        return Err(invalid(format!("{context} rotation is a zero quaternion")));
    }
    for component in rotation.iter_mut() {
        *component /= norm;
    }
    let scale = number_array::<3>(
        node.get("scale"),
        [1.0, 1.0, 1.0],
        &format!("{context} scale"),
    )?;
    Ok(mat_from_trs(translation, rotation, scale))
}

// ---------------------------------------------------------------------
// The lowering
// ---------------------------------------------------------------------

/// Lowers a GLB to a `lumen-rig/1` record under the G-1
/// rulings (module docs). `rig_name` is the document's name
/// (ruling 6 supplies it from the file stem at the CLI).
/// Fail-closed: any structural defect is a typed
/// [`FactoryError`], never a panic or a partial record.
pub fn glb_to_rig(bytes: &[u8], rig_name: &str) -> Result<RigRecord, FactoryError> {
    validate_rig_name(rig_name)?;
    let parts = parse_glb_parts(bytes)?;
    let doc = &parts.json;

    let nodes_json = doc
        .get("nodes")
        .and_then(Value::as_array)
        .ok_or_else(|| invalid("glb carries no nodes array"))?;
    if nodes_json.is_empty() {
        return Err(invalid("glb carries no nodes"));
    }
    let node_count = nodes_json.len();

    // Parent map from children lists (glTF declares hierarchy
    // top-down). A node claimed by two parents is malformed.
    let mut parent: Vec<Option<usize>> = vec![None; node_count];
    for (index, node) in nodes_json.iter().enumerate() {
        let children = index_array(node.get("children"), &format!("node {index} children"))?;
        for child in children {
            if child >= node_count {
                return Err(invalid(format!(
                    "node {index} child {child} is out of range"
                )));
            }
            match parent[child] {
                Some(other) if other != index => {
                    return Err(invalid(format!(
                        "node {child} is claimed by two parents ({other} and {index})"
                    )));
                }
                _ => parent[child] = Some(index),
            }
        }
    }

    // World matrices, memoised over the parent chains.
    let mut locals: Vec<Mat4> = Vec::with_capacity(node_count);
    for (index, node) in nodes_json.iter().enumerate() {
        locals.push(node_local_matrix(node, index)?);
    }
    let mut worlds: Vec<Option<Mat4>> = vec![None; node_count];
    let mut visiting: Vec<bool> = vec![false; node_count];
    fn world(
        index: usize,
        parent: &[Option<usize>],
        locals: &[Mat4],
        worlds: &mut Vec<Option<Mat4>>,
        visiting: &mut Vec<bool>,
    ) -> Result<Mat4, FactoryError> {
        if let Some(done) = worlds[index] {
            return Ok(done);
        }
        if visiting[index] {
            return Err(invalid(format!("node hierarchy cycles at node {index}")));
        }
        visiting[index] = true;
        let composed = match parent[index] {
            Some(p) => {
                let parent_world = world(p, parent, locals, worlds, visiting)?;
                mat_mul(&parent_world, &locals[index])
            }
            None => locals[index],
        };
        visiting[index] = false;
        worlds[index] = Some(composed);
        Ok(composed)
    }
    for index in 0..node_count {
        world(index, &parent, &locals, &mut worlds, &mut visiting)?;
    }
    let worlds: Vec<Mat4> = worlds
        .into_iter()
        .map(|w| w.expect("every node's world matrix was composed"))
        .collect();

    // Ruling 1: the node set is the union of all skins' joints,
    // in skin order then joint order.
    let skins_json = doc.get("skins").and_then(Value::as_array);
    let mut skins: Vec<Vec<usize>> = Vec::new();
    if let Some(raw_skins) = skins_json {
        for (skin_index, skin) in raw_skins.iter().enumerate() {
            let joints = index_array(skin.get("joints"), &format!("skin {skin_index} joints"))?;
            for joint in &joints {
                if *joint >= node_count {
                    return Err(invalid(format!(
                        "skin {skin_index} joint {joint} is out of range"
                    )));
                }
            }
            skins.push(joints);
        }
    }
    // PMX-import/1 outputs (skin extras carrying
    // `pmx_provenance`, the same test `gltf_ingest` applies)
    // repeat the model-global PMX morph set on every mesh;
    // their morph channels merge by target name (ruling 2's
    // PMX exception in the module docs).
    let pmx_global_morphs = skins_json.is_some_and(|raw_skins| {
        raw_skins.iter().any(|skin| {
            skin.get("extras")
                .and_then(|extras| extras.get("pmx_provenance"))
                .is_some()
        })
    });
    let mut joint_order: Vec<usize> = Vec::new();
    let mut is_joint: HashSet<usize> = HashSet::new();
    for skin in &skins {
        for joint in skin {
            if is_joint.insert(*joint) {
                joint_order.push(*joint);
            }
        }
    }
    if joint_order.is_empty() {
        return Err(invalid(
            "glb carries no skin joints: a lumen-rig/1 lowering needs a skinned mesh (G-1 ruling 1)",
        ));
    }
    if joint_order.len() > NODES_MAX {
        return Err(invalid(format!(
            "{} skin joints, over the lumen-rig/1 limit of {NODES_MAX} nodes",
            joint_order.len()
        )));
    }

    // Rig parent: nearest joint ancestor, or none.
    let rig_parent = |joint: usize| -> Option<usize> {
        let mut cursor = parent[joint];
        while let Some(candidate) = cursor {
            if is_joint.contains(&candidate) {
                return Some(candidate);
            }
            cursor = parent[candidate];
        }
        None
    };
    let mut rig_parents: HashMap<usize, Option<usize>> = HashMap::new();
    for joint in &joint_order {
        rig_parents.insert(*joint, rig_parent(*joint));
    }

    // Node ids (same id discipline as ruling 2, with a
    // `joint_<n>` synthesis for unnamed joints).
    let node_name = |index: usize| -> String {
        nodes_json[index]
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string()
    };
    let mut used_node_ids: HashSet<String> = HashSet::new();
    let mut node_ids: HashMap<usize, String> = HashMap::new();
    for (union_index, joint) in joint_order.iter().enumerate() {
        let raw = node_name(*joint);
        let base = if raw.is_empty() {
            format!("joint_{union_index}")
        } else {
            raw
        };
        let alternate = with_suffix(&base, &format!("#{joint}"));
        let id = claim_id(&base, &alternate, &mut used_node_ids);
        node_ids.insert(*joint, id);
    }

    // Emission order: depth-first from the root joints,
    // children in joint-union order — parents always precede
    // children, as the loader requires.
    let mut children_of: HashMap<usize, Vec<usize>> = HashMap::new();
    let mut roots: Vec<usize> = Vec::new();
    for joint in &joint_order {
        match rig_parents[joint] {
            Some(p) => children_of.entry(p).or_default().push(*joint),
            None => roots.push(*joint),
        }
    }
    let mut emission: Vec<usize> = Vec::with_capacity(joint_order.len());
    let mut stack: Vec<usize> = roots.iter().rev().copied().collect();
    while let Some(joint) = stack.pop() {
        emission.push(joint);
        if let Some(children) = children_of.get(&joint) {
            for child in children.iter().rev() {
                stack.push(*child);
            }
        }
    }
    debug_assert_eq!(emission.len(), joint_order.len());

    // Rest transforms re-expressed relative to the rig parent.
    let mut rig_nodes: Vec<RigNode> = Vec::with_capacity(emission.len());
    for joint in &emission {
        let relative = match rig_parents[joint] {
            Some(p) => {
                let inverse = mat_invert_affine(&worlds[p]).ok_or_else(|| {
                    invalid(format!(
                        "joint {:?} has a singular parent world transform",
                        node_name(*joint)
                    ))
                })?;
                mat_mul(&inverse, &worlds[*joint])
            }
            None => worlds[*joint],
        };
        let (t, q, s) = mat_decompose(&relative).ok_or_else(|| {
            invalid(format!(
                "joint {:?} rest transform is singular",
                node_name(*joint)
            ))
        })?;
        // A sheared relative transform has no TRS spelling;
        // refuse it rather than approximate silently.
        let recomposed = mat_from_trs(t, q, s);
        let max_diff = relative
            .iter()
            .zip(recomposed.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f64, f64::max);
        if max_diff > 1e-5 {
            return Err(invalid(format!(
                "joint {:?} rest transform carries shear and cannot be spelled in lumen-rig/1 TRS",
                node_name(*joint)
            )));
        }
        let check = |values: [f64; 3], what: &str| -> Result<[f32; 3], FactoryError> {
            let mut out = [0.0f32; 3];
            for (slot, value) in out.iter_mut().zip(values.iter()) {
                if !value.is_finite() || value.abs() > COORD_MAGNITUDE_MAX {
                    return Err(invalid(format!(
                        "joint {:?} {what} component {value} exceeds the lumen-rig/1 magnitude cap",
                        node_name(*joint)
                    )));
                }
                *slot = *value as f32;
            }
            Ok(out)
        };
        rig_nodes.push(RigNode {
            id: node_ids[joint].clone(),
            parent: rig_parents[joint].map(|p| node_ids[&p].clone()),
            translation: check(t, "translation")?,
            rotation: {
                let mut out = [0.0f32; 4];
                for (slot, value) in out.iter_mut().zip(q.iter()) {
                    *slot = *value as f32;
                }
                out
            },
            scale: check(s, "scale")?,
        });
    }

    // Morphs (rulings 2 and 3). Meshes are visited in the
    // order their first carrying node appears; a mesh carried
    // by several nodes is lowered once, under its first
    // carrier.
    let meshes_json = doc
        .get("meshes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let root_joint = |skin: &[usize]| -> Option<usize> {
        skin.iter()
            .copied()
            .find(|joint| rig_parents[joint].is_none())
            .or_else(|| skin.first().copied())
    };
    let owner_joint = |carrier: usize| -> usize {
        if is_joint.contains(&carrier) {
            return carrier;
        }
        if let Some(skin_index) = nodes_json[carrier]
            .get("skin")
            .and_then(Value::as_u64)
            .and_then(|i| usize::try_from(i).ok())
            && let Some(skin) = skins.get(skin_index)
                && let Some(root) = root_joint(skin) {
                    return root;
                }
        let mut cursor = parent[carrier];
        while let Some(candidate) = cursor {
            if is_joint.contains(&candidate) {
                return candidate;
            }
            cursor = parent[candidate];
        }
        roots[0]
    };

    let mut used_morph_ids: HashSet<String> = HashSet::new();
    let mut rig_morphs: Vec<RigMorph> = Vec::new();
    let mut pmx_emitted: HashSet<String> = HashSet::new();
    let mut lowered_meshes: HashSet<usize> = HashSet::new();
    for (carrier, node) in nodes_json.iter().enumerate() {
        let Some(mesh_index) = node.get("mesh").and_then(Value::as_u64) else {
            continue;
        };
        let mesh_index = usize::try_from(mesh_index)
            .map_err(|_| invalid(format!("node {carrier} mesh index out of range")))?;
        if mesh_index >= meshes_json.len() {
            return Err(invalid(format!(
                "node {carrier} mesh {mesh_index} is out of range"
            )));
        }
        if !lowered_meshes.insert(mesh_index) {
            continue;
        }
        let mesh = &meshes_json[mesh_index];
        // Channel count: the widest primitive target list.
        let mut channel_count = 0usize;
        if let Some(primitives) = mesh.get("primitives").and_then(Value::as_array) {
            for primitive in primitives {
                if let Some(targets) = primitive.get("targets").and_then(Value::as_array) {
                    channel_count = channel_count.max(targets.len());
                }
            }
        }
        if channel_count == 0 {
            continue;
        }
        // Target names from the mesh extras (Blender-style
        // `extras.targetNames`); a missing or short list leaves
        // the remaining channels to the synthesis rule.
        let mut target_names: Vec<String> = Vec::new();
        if let Some(names) = mesh
            .get("extras")
            .and_then(|extras| extras.get("targetNames"))
        {
            let names = names
                .as_array()
                .ok_or_else(|| invalid(format!("mesh {mesh_index} targetNames is not an array")))?;
            for (position, name) in names.iter().enumerate() {
                let name = name.as_str().ok_or_else(|| {
                    invalid(format!(
                        "mesh {mesh_index} targetNames[{position}] is not a string"
                    ))
                })?;
                target_names.push(name.to_string());
            }
        }
        let mesh_label = mesh
            .get("name")
            .and_then(Value::as_str)
            .filter(|name| !name.is_empty())
            .map(str::to_string)
            .unwrap_or_else(|| format!("mesh{mesh_index}"));
        let owner_id = node_ids[&owner_joint(carrier)].clone();
        for position in 0..channel_count {
            let raw = target_names.get(position).cloned().unwrap_or_default();
            if pmx_global_morphs && !raw.is_empty() && !pmx_emitted.insert(raw.clone()) {
                // A later mesh's copy of a model-global PMX
                // morph: already emitted under its first
                // carrier.
                continue;
            }
            let base = if raw.is_empty() {
                format!("morph_{mesh_index}_{position}")
            } else {
                raw.clone()
            };
            let alternate = with_suffix(&format!("{mesh_label}#{base}"), "");
            let id = claim_id(&base, &alternate, &mut used_morph_ids);
            rig_morphs.push(RigMorph {
                id,
                node: owner_id.clone(),
                face: raw.starts_with(FACE_PREFIX),
            });
        }
    }

    // Ruling 5: the ceiling refuses whole, naming cap + count.
    if rig_morphs.len() > MORPHS_MAX {
        return Err(FactoryError::MorphCeiling {
            count: rig_morphs.len(),
            cap: MORPHS_MAX,
        });
    }

    // Ruling 4: one parameter per morph, bound to it.
    let rig_parameters: Vec<RigParameter> = rig_morphs
        .iter()
        .map(|morph| RigParameter {
            id: morph.id.clone(),
            default: [0.0, 0.0],
            bind: RigBind {
                field: "morph".to_string(),
                morph: morph.id.clone(),
            },
        })
        .collect();

    Ok(RigRecord {
        format: RIG_SCHEMA.to_string(),
        name: rig_name.to_string(),
        nodes: rig_nodes,
        morphs: rig_morphs,
        parameters: rig_parameters,
        sprites: Vec::new(),
    })
}
