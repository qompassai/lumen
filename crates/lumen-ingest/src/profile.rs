//! Skeleton profiles: versioned documents (format
//! `lumen-ingest-profile/1`) declaring one source ecosystem's
//! joint set, hierarchy, rest pose, frame conventions, and
//! units — as data, with sources cited per profile
//! (INGEST-PLAN.md §3.1).
//!
//! The frame is declared in semantic direction words against
//! the canonical frame (crate docs): each profile axis names
//! the canonical direction it points along (`left`, `right`,
//! `up`, `down`, `forward`, `back`). The basis matrix is
//! derived from the declaration and its determinant must
//! agree with the declared handedness — a profile that
//! contradicts itself does not parse.

use serde_json::Value;

use crate::math::{Mat3, Quat, Vec3, m_det, v_len};
use crate::{IngestResult, malformed};

/// The profile document format stamp.
pub const PROFILE_FORMAT: &str = "lumen-ingest-profile/1";
/// Maximum joints in one profile.
pub const PROFILE_JOINTS_MAX: usize = 512;
/// Maximum morph names in one profile.
pub const PROFILE_MORPHS_MAX: usize = 256;

/// Whether a joint must be mapped for an ingest to proceed
/// (`Required`) or may ride a mapping document's authored
/// drop list (`Optional`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JointClass {
    /// Spine/limb/head/root-class: dropping is a refusal.
    Required,
    /// Fingers, toes beyond the mapped set, eye bones,
    /// intermediate segments: droppable when the drop is
    /// authored in the mapping document.
    Optional,
}

/// One joint of a profile skeleton.
#[derive(Debug, Clone, PartialEq)]
pub struct ProfileJoint {
    /// Joint name in the ecosystem's own naming.
    pub name: String,
    /// Parent joint name, or `None` for the root. Parents
    /// precede children in document order.
    pub parent: Option<String>,
    /// Required or optional class.
    pub class: JointClass,
    /// Rest offset from the parent joint, in profile units,
    /// in the parent joint's rest frame.
    pub rest_offset: Vec3,
    /// Rest local rotation (unit quaternion).
    pub rest_rotation: Quat,
    /// The joint's declared flexion axis in its parent's rest
    /// frame, where the ecosystem declares one (hinge joints).
    /// Data, per the D17 lesson — never assumed to be a local
    /// principal axis.
    pub flexion_axis: Option<Vec3>,
    /// The words that say what positive rotation about the
    /// flexion axis does ("the shin folds backward").
    pub flexion_note: Option<String>,
}

/// Where a profile's joint positions sit on the segments
/// they name — the convention the direction-transfer mode
/// reads source segment directions under. Declared per
/// profile document (`segment_convention`); a profile that
/// does not declare one parses fine and runs the
/// world-delta mode, but the direction mode refuses it by
/// name rather than guess (Phase C cure).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SegmentConvention {
    /// Joint positions are DISTAL: the joint named by a
    /// bone sits at that bone's far end — the segment a
    /// joint's rotation steers runs from its parent joint's
    /// position to its own (Acclaim/ASF convention).
    Distal,
    /// Joint positions are PROXIMAL: a joint sits at its
    /// own pivot — the segment its rotation steers runs
    /// from its own position to its principal child's
    /// (BVH / node-rig convention).
    Proximal,
}

/// A validated skeleton profile.
#[derive(Debug, Clone, PartialEq)]
pub struct Profile {
    /// Profile name (e.g. `valve-biped`).
    pub name: String,
    /// Profile document version.
    pub version: u64,
    /// Human description of the ecosystem.
    pub ecosystem: String,
    /// Metres per profile unit.
    pub unit_meters: f64,
    /// The derived basis matrix: profile-frame vectors to
    /// canonical-frame vectors (columns are the images of the
    /// profile's x, y, z axes).
    pub basis: Mat3,
    /// The basis determinant: +1 right-handed, -1 left-handed.
    pub basis_det: f64,
    /// Whether the profile declared itself left-handed.
    pub left_handed: bool,
    /// The declared segment convention, where the document
    /// declares one (see [`SegmentConvention`]).
    pub segment_convention: Option<SegmentConvention>,
    /// Joints in document order (parents precede children).
    pub joints: Vec<ProfileJoint>,
    /// The ecosystem's morph-name set, where one exists.
    pub morphs: Vec<String>,
    /// Sources cited by the document.
    pub sources: Vec<String>,
    /// Free notes carried by the document.
    pub notes: String,
    /// SHA-256 of the document's canonical JSON form.
    pub hash: String,
}

impl Profile {
    /// Parses and validates a profile document.
    pub fn parse(bytes: &[u8]) -> IngestResult<Profile> {
        let doc: Value = serde_json::from_slice(bytes)
            .map_err(|error| malformed(format!("profile document is not JSON: {error}")))?;
        Self::from_value(&doc)
    }

    /// Validates an already-parsed profile document.
    pub fn from_value(doc: &Value) -> IngestResult<Profile> {
        let root = doc
            .as_object()
            .ok_or_else(|| malformed("the profile document root is not an object"))?;
        match root.get("format").and_then(Value::as_str) {
            Some(token) if token == PROFILE_FORMAT => {}
            Some(token) => {
                return Err(malformed(format!(
                    "format stamp is {token:?}, not {PROFILE_FORMAT:?}"
                )));
            }
            None => return Err(malformed("the format field is missing or not a string")),
        }
        let name = text_field(root, "name")?;
        let version = root
            .get("version")
            .and_then(Value::as_u64)
            .filter(|v| *v >= 1)
            .ok_or_else(|| malformed("version is missing or not a positive integer"))?;
        let ecosystem = text_field(root, "ecosystem")?;
        let unit_meters = root
            .get("unit_meters")
            .and_then(Value::as_f64)
            .filter(|v| v.is_finite() && *v > 0.0)
            .ok_or_else(|| malformed("unit_meters is missing or not a positive number"))?;
        let notes = root
            .get("notes")
            .and_then(Value::as_str)
            .unwrap_or("")
            .to_string();
        let sources = string_list(root, "sources")?;
        let (basis, basis_det, left_handed) = parse_frame(root)?;
        let joints = parse_joints(root)?;
        let morphs = string_list(root, "morphs")?;
        if morphs.len() > PROFILE_MORPHS_MAX {
            return Err(malformed(format!(
                "{} morphs, over the {PROFILE_MORPHS_MAX} limit",
                morphs.len()
            )));
        }
        let segment_convention = match root.get("segment_convention") {
            None => None,
            Some(value) => match value.as_str() {
                Some("distal") => Some(SegmentConvention::Distal),
                Some("proximal") => Some(SegmentConvention::Proximal),
                _ => {
                    return Err(malformed(format!(
                        "segment_convention {value:?} is not \"distal\" or \"proximal\""
                    )));
                }
            },
        };
        let hash = lumen_engine::canonical::sha256_hex(
            lumen_engine::canonical::to_canonical_json(doc).as_bytes(),
        );
        Ok(Profile {
            name,
            version,
            ecosystem,
            unit_meters,
            basis,
            basis_det,
            left_handed,
            segment_convention,
            joints,
            morphs,
            sources,
            notes,
            hash,
        })
    }

    /// Arena index of a joint name.
    pub fn joint_index(&self, name: &str) -> Option<usize> {
        self.joints.iter().position(|j| j.name == name)
    }

    /// Parent arena indices, aligned with `joints`.
    pub fn parents(&self) -> Vec<Option<usize>> {
        self.joints
            .iter()
            .map(|j| j.parent.as_deref().and_then(|p| self.joint_index(p)))
            .collect()
    }
}

/// The canonical direction vector for a semantic direction
/// word, in the canonical frame (x = left, y = up,
/// z = forward).
fn direction_vector(word: &str) -> IngestResult<Vec3> {
    match word {
        "left" => Ok([1.0, 0.0, 0.0]),
        "right" => Ok([-1.0, 0.0, 0.0]),
        "up" => Ok([0.0, 1.0, 0.0]),
        "down" => Ok([0.0, -1.0, 0.0]),
        "forward" => Ok([0.0, 0.0, 1.0]),
        "back" => Ok([0.0, 0.0, -1.0]),
        other => Err(malformed(format!(
            "frame direction {other:?} is not left/right/up/down/forward/back"
        ))),
    }
}

/// Derives the basis matrix from the frame declaration and
/// checks the declared handedness against its determinant.
fn parse_frame(root: &serde_json::Map<String, Value>) -> IngestResult<(Mat3, f64, bool)> {
    let frame = root
        .get("frame")
        .and_then(Value::as_object)
        .ok_or_else(|| malformed("frame is missing or not an object"))?;
    let mut columns = [[0.0; 3]; 3];
    for (i, axis) in ["x", "y", "z"].iter().enumerate() {
        let word = frame
            .get(*axis)
            .and_then(Value::as_str)
            .ok_or_else(|| malformed(format!("frame.{axis} is missing or not a string")))?;
        let v = direction_vector(word)?;
        for (row, component) in v.iter().enumerate() {
            columns[row][i] = *component;
        }
    }
    // The three declared axes must be mutually orthogonal
    // unit directions on three distinct canonical axes.
    let det = m_det(columns);
    if det.abs() != 1.0 {
        return Err(malformed(format!(
            "frame axes do not form an orthonormal basis (determinant {det})"
        )));
    }
    let left_handed = match frame.get("handedness").and_then(Value::as_str) {
        Some("left") => true,
        Some("right") => false,
        _ => return Err(malformed("frame.handedness is not \"left\" or \"right\"")),
    };
    if (det < 0.0) != left_handed {
        return Err(crate::IngestError::new(
            "LMN-ING-FRAME",
            format!(
                "declared handedness contradicts the derived basis: axes give \
                 determinant {det:+}, handedness says {}",
                if left_handed { "left" } else { "right" }
            ),
        ));
    }
    Ok((columns, det, left_handed))
}

fn parse_joints(root: &serde_json::Map<String, Value>) -> IngestResult<Vec<ProfileJoint>> {
    let raw = root
        .get("joints")
        .and_then(Value::as_array)
        .ok_or_else(|| malformed("joints is missing or not an array"))?;
    if raw.is_empty() {
        return Err(malformed("the profile carries no joints"));
    }
    if raw.len() > PROFILE_JOINTS_MAX {
        return Err(malformed(format!(
            "{} joints, over the {PROFILE_JOINTS_MAX} limit",
            raw.len()
        )));
    }
    let mut joints: Vec<ProfileJoint> = Vec::with_capacity(raw.len());
    for (index, item) in raw.iter().enumerate() {
        let obj = item
            .as_object()
            .ok_or_else(|| malformed(format!("joint {index} is not an object")))?;
        let name = text_field(obj, "name")?;
        if joints.iter().any(|j: &ProfileJoint| j.name == name) {
            return Err(malformed(format!("duplicate joint name {name:?}")));
        }
        let parent = match obj.get("parent") {
            None | Some(Value::Null) => None,
            Some(Value::String(p)) => {
                if !joints.iter().any(|j: &ProfileJoint| &j.name == p) {
                    return Err(malformed(format!(
                        "joint {name:?} parent {p:?} is not a preceding joint; \
                         parents precede children in document order"
                    )));
                }
                Some(p.clone())
            }
            Some(_) => {
                return Err(malformed(format!("joint {name:?} parent is not a string")));
            }
        };
        let class = match obj.get("class").and_then(Value::as_str) {
            Some("required") => JointClass::Required,
            Some("optional") => JointClass::Optional,
            _ => {
                return Err(malformed(format!(
                    "joint {name:?} class is not \"required\" or \"optional\""
                )));
            }
        };
        let rest_offset = vec3_field(obj, "rest_offset", &name)?;
        let rest_rotation = match obj.get("rest_rotation") {
            None => crate::math::QUAT_IDENTITY,
            Some(v) => {
                let q = vec4(v, &format!("joint {name} rest_rotation"))?;
                let norm = (q.iter().map(|c| c * c).sum::<f64>()).sqrt();
                if (norm - 1.0).abs() > 1e-3 {
                    return Err(malformed(format!(
                        "joint {name} rest_rotation is not a unit quaternion (norm {norm})"
                    )));
                }
                q
            }
        };
        let flexion_axis = match obj.get("flexion_axis") {
            None => None,
            Some(v) => {
                let axis = vec3(v, &format!("joint {name} flexion_axis"))?;
                if (v_len(axis) - 1.0).abs() > 1e-3 {
                    return Err(malformed(format!(
                        "joint {name} flexion_axis is not a unit vector"
                    )));
                }
                Some(axis)
            }
        };
        let flexion_note = obj
            .get("flexion_note")
            .and_then(Value::as_str)
            .map(str::to_string);
        if flexion_axis.is_some() && flexion_note.is_none() {
            return Err(malformed(format!(
                "joint {name} declares a flexion_axis without flexion_note words"
            )));
        }
        joints.push(ProfileJoint {
            name,
            parent,
            class,
            rest_offset,
            rest_rotation,
            flexion_axis,
            flexion_note,
        });
    }
    Ok(joints)
}

pub(crate) fn text_field(
    parent: &serde_json::Map<String, Value>,
    field: &str,
) -> IngestResult<String> {
    match parent.get(field).and_then(Value::as_str) {
        Some(s) if !s.is_empty() => Ok(s.to_string()),
        _ => Err(malformed(format!(
            "field {field} is missing, not a string, or empty"
        ))),
    }
}

pub(crate) fn string_list(
    parent: &serde_json::Map<String, Value>,
    field: &str,
) -> IngestResult<Vec<String>> {
    match parent.get(field) {
        None => Ok(Vec::new()),
        Some(Value::Array(items)) => {
            let mut out = Vec::with_capacity(items.len());
            for item in items {
                match item.as_str() {
                    Some(s) => out.push(s.to_string()),
                    None => {
                        return Err(malformed(format!("{field} carries a non-string entry")));
                    }
                }
            }
            Ok(out)
        }
        Some(_) => Err(malformed(format!("{field} is not an array"))),
    }
}

pub(crate) fn vec3(value: &Value, context: &str) -> IngestResult<Vec3> {
    let arr = value
        .as_array()
        .filter(|a| a.len() == 3)
        .ok_or_else(|| malformed(format!("{context} is not a 3-component array")))?;
    let mut out = [0.0; 3];
    for (i, item) in arr.iter().enumerate() {
        out[i] = item
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(|| malformed(format!("{context} component {i} is not a finite number")))?;
    }
    Ok(out)
}

pub(crate) fn vec4(value: &Value, context: &str) -> IngestResult<Quat> {
    let arr = value
        .as_array()
        .filter(|a| a.len() == 4)
        .ok_or_else(|| malformed(format!("{context} is not a 4-component array")))?;
    let mut out = [0.0; 4];
    for (i, item) in arr.iter().enumerate() {
        out[i] = item
            .as_f64()
            .filter(|v| v.is_finite())
            .ok_or_else(|| malformed(format!("{context} component {i} is not a finite number")))?;
    }
    Ok(out)
}

fn vec3_field(
    parent: &serde_json::Map<String, Value>,
    field: &str,
    joint: &str,
) -> IngestResult<Vec3> {
    let value = parent
        .get(field)
        .ok_or_else(|| malformed(format!("joint {joint} is missing {field}")))?;
    vec3(value, &format!("joint {joint} {field}"))
}

// ---------------------------------------------------------------------
// The embedded profile registry (Phase 0 documents of record)
// ---------------------------------------------------------------------

const VALVE_BIPED_JSON: &str = include_str!("../profiles/valve-biped.json");
const CMU_BVH_JSON: &str = include_str!("../profiles/cmu-bvh.json");
const MMD_STANDARD_JSON: &str = include_str!("../profiles/mmd-standard.json");
const MIXAMO_JSON: &str = include_str!("../profiles/mixamo.json");
const MOCAP_CANONICAL_JSON: &str = include_str!("../profiles/mocap-canonical.json");

/// The names of the registered profiles, in registry order.
pub fn registered_profile_names() -> [&'static str; 5] {
    [
        "valve-biped",
        "cmu-bvh",
        "mmd-standard",
        "mixamo",
        "mocap-canonical",
    ]
}

/// Loads a registered profile by name.
pub fn registered_profile(name: &str) -> IngestResult<Profile> {
    let text = match name {
        "valve-biped" => VALVE_BIPED_JSON,
        "cmu-bvh" => CMU_BVH_JSON,
        "mmd-standard" => MMD_STANDARD_JSON,
        "mixamo" => MIXAMO_JSON,
        "mocap-canonical" => MOCAP_CANONICAL_JSON,
        other => {
            return Err(crate::IngestError::new(
                "LMN-ING-PROFILE-UNKNOWN",
                format!("no registered profile named {other:?}"),
            ));
        }
    };
    Profile::parse(text.as_bytes())
}
