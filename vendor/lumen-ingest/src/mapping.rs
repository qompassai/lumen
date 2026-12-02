//! Mapping documents (format `lumen-ingest-mapping/1`): the
//! explicit, hash-pinned joint-by-joint map between one
//! skeleton profile and one estate rig, with authored drop
//! lists (INGEST-PLAN.md §3.1–3.2).
//!
//! Validation is where the refusal discipline lives:
//!
//! - every joint of the source profile is either mapped or
//!   drop-listed — anything else is `LMN-ING-UNMAPPED`,
//!   naming the joints;
//! - a drop-list entry naming a **required**-class joint is
//!   `LMN-ING-DROP-REQUIRED` — the drop list is authored for
//!   optional classes (fingers, intermediate segments, eye
//!   bones), never discovered after the fact and never a
//!   route around mapping the body;
//! - two source joints claiming one target node is
//!   `LMN-ING-COLLISION`;
//! - every target named must exist on the rig (nodes for
//!   joints, morph channels for morphs).

use serde_json::Value;

use lumen_engine::rig::Rig;

use crate::profile::{JointClass, Profile, text_field};
use crate::{IngestError, IngestResult, malformed};

/// The mapping document format stamp.
pub const MAPPING_FORMAT: &str = "lumen-ingest-mapping/1";

/// One authored drop entry: a name and the reason it drops.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DropEntry {
    /// The dropped joint or morph name.
    pub name: String,
    /// Why it drops (recorded in every ingest record that
    /// uses this mapping).
    pub reason: String,
}

/// The leg-length declaration: root translation scales by
/// the ratio of the two skeletons' leg lengths, measured
/// between these hip and ankle joints (§3.4 of the plan:
/// the scale rule is stated in the mapping document).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LegLength {
    /// Source profile hip joint (the upper-leg joint).
    pub source_hip: String,
    /// Source profile ankle joint (the foot joint).
    pub source_ankle: String,
    /// Target rig hip node.
    pub target_hip: String,
    /// Target rig ankle node.
    pub target_ankle: String,
}

/// A validated mapping document.
#[derive(Debug, Clone, PartialEq)]
pub struct Mapping {
    /// Mapping name.
    pub name: String,
    /// Source profile name.
    pub source_profile: String,
    /// Source profile version the mapping was authored
    /// against.
    pub source_profile_version: u64,
    /// Target rig name.
    pub target_rig: String,
    /// The leg-length declaration.
    pub leg_length: LegLength,
    /// Source joint -> target node id, in document order.
    pub joints: Vec<(String, String)>,
    /// Authored joint drops.
    pub drop_joints: Vec<DropEntry>,
    /// Source morph -> target morph id.
    pub morphs: Vec<(String, String)>,
    /// Authored morph drops.
    pub drop_morphs: Vec<DropEntry>,
    /// SHA-256 of the document's canonical JSON form. The
    /// mapping hash is pinned into the ingest record and the
    /// clip's provenance: changing a mapping changes the
    /// freeze, deliberately.
    pub hash: String,
}

impl Mapping {
    /// Parses a mapping document (structural validation
    /// only; use [`Mapping::validate`] for the profile/rig
    /// cross-checks).
    pub fn parse(bytes: &[u8]) -> IngestResult<Mapping> {
        let doc: Value = serde_json::from_slice(bytes)
            .map_err(|error| malformed(format!("mapping document is not JSON: {error}")))?;
        Self::from_value(&doc)
    }

    /// Validates an already-parsed mapping document's shape.
    pub fn from_value(doc: &Value) -> IngestResult<Mapping> {
        let root = doc
            .as_object()
            .ok_or_else(|| malformed("the mapping document root is not an object"))?;
        match root.get("format").and_then(Value::as_str) {
            Some(token) if token == MAPPING_FORMAT => {}
            Some(token) => {
                return Err(malformed(format!(
                    "format stamp is {token:?}, not {MAPPING_FORMAT:?}"
                )));
            }
            None => return Err(malformed("the format field is missing or not a string")),
        }
        let name = text_field(root, "name")?;
        let source_profile = text_field(root, "source_profile")?;
        let source_profile_version = root
            .get("source_profile_version")
            .and_then(Value::as_u64)
            .filter(|v| *v >= 1)
            .ok_or_else(|| malformed("source_profile_version is missing or not positive"))?;
        let target_rig = text_field(root, "target_rig")?;
        let leg = root
            .get("leg_length")
            .and_then(Value::as_object)
            .ok_or_else(|| malformed("leg_length is missing or not an object"))?;
        let leg_length = LegLength {
            source_hip: text_field(leg, "source_hip")?,
            source_ankle: text_field(leg, "source_ankle")?,
            target_hip: text_field(leg, "target_hip")?,
            target_ankle: text_field(leg, "target_ankle")?,
        };
        let joints = pair_list(root, "joints")?;
        let morphs = pair_list(root, "morphs")?;
        let drop_joints = drop_list(root, "drop_joints")?;
        let drop_morphs = drop_list(root, "drop_morphs")?;
        let hash = lumen_engine::canonical::sha256_hex(
            lumen_engine::canonical::to_canonical_json(doc).as_bytes(),
        );
        Ok(Mapping {
            name,
            source_profile,
            source_profile_version,
            target_rig,
            leg_length,
            joints,
            drop_joints,
            morphs,
            drop_morphs,
            hash,
        })
    }

    /// Cross-validates the mapping against its profile and
    /// target rig. This is the refusal gate of §3.2.
    pub fn validate(&self, profile: &Profile, rig: &Rig) -> IngestResult<()> {
        if self.source_profile != profile.name || self.source_profile_version != profile.version {
            return Err(IngestError::new(
                "LMN-ING-PROFILE-MISMATCH",
                format!(
                    "mapping {:?} was authored for profile {} v{}, not {} v{}",
                    self.name,
                    self.source_profile,
                    self.source_profile_version,
                    profile.name,
                    profile.version
                ),
            ));
        }
        if self.target_rig != rig.name {
            return Err(IngestError::new(
                "LMN-ING-RIG-MISMATCH",
                format!(
                    "mapping {:?} targets rig {:?}, not {:?}",
                    self.name, self.target_rig, rig.name
                ),
            ));
        }
        // Joint coverage: every profile joint is mapped or
        // dropped, exactly once.
        let mut unmapped: Vec<&str> = Vec::new();
        for joint in &profile.joints {
            let mapped = self.joints.iter().any(|(s, _)| s == &joint.name);
            let dropped = self.drop_joints.iter().any(|d| d.name == joint.name);
            if mapped && dropped {
                return Err(IngestError::new(
                    "LMN-ING-DOUBLE-COVER",
                    format!(
                        "joint {:?} is both mapped and drop-listed in mapping {:?}",
                        joint.name, self.name
                    ),
                ));
            }
            if !mapped && !dropped {
                unmapped.push(&joint.name);
            }
        }
        if !unmapped.is_empty() {
            return Err(IngestError::new(
                "LMN-ING-UNMAPPED",
                format!(
                    "mapping {:?} neither maps nor drop-lists profile joints: {}",
                    self.name,
                    unmapped.join(", ")
                ),
            ));
        }
        // Mapping/drop entries must name real profile joints.
        for (source, _) in &self.joints {
            if profile.joint_index(source).is_none() {
                return Err(IngestError::new(
                    "LMN-ING-UNKNOWN-JOINT",
                    format!(
                        "mapping {:?} maps {source:?}, which is not a joint of profile {}",
                        self.name, profile.name
                    ),
                ));
            }
        }
        for drop in &self.drop_joints {
            let joint = profile
                .joint_index(&drop.name)
                .and_then(|i| profile.joints.get(i));
            match joint {
                None => {
                    return Err(IngestError::new(
                        "LMN-ING-UNKNOWN-JOINT",
                        format!(
                            "mapping {:?} drop-lists {:?}, which is not a joint of profile {}",
                            self.name, drop.name, profile.name
                        ),
                    ));
                }
                Some(j) if j.class == JointClass::Required => {
                    return Err(IngestError::new(
                        "LMN-ING-DROP-REQUIRED",
                        format!(
                            "mapping {:?} drop-lists required joint {:?}; required \
                             (spine/limb/head/root) joints must be mapped, never dropped",
                            self.name, drop.name
                        ),
                    ));
                }
                _ => {}
            }
        }
        // Targets must exist, and no two sources may claim
        // one target node.
        let mut claimed: Vec<&str> = Vec::new();
        for (source, target) in &self.joints {
            if rig.node_index(target).is_none() {
                return Err(IngestError::new(
                    "LMN-ING-UNKNOWN-TARGET",
                    format!(
                        "mapping {:?} sends {source:?} to rig node {target:?}, \
                         which rig {:?} does not carry",
                        self.name, rig.name
                    ),
                ));
            }
            if claimed.contains(&target.as_str()) {
                return Err(IngestError::new(
                    "LMN-ING-COLLISION",
                    format!(
                        "mapping {:?} sends two source joints to rig node {target:?}",
                        self.name
                    ),
                ));
            }
            claimed.push(target.as_str());
        }
        // Morph coverage against the profile's morph set.
        for morph in &profile.morphs {
            let mapped = self.morphs.iter().any(|(s, _)| s == morph);
            let dropped = self.drop_morphs.iter().any(|d| &d.name == morph);
            if mapped && dropped {
                return Err(IngestError::new(
                    "LMN-ING-DOUBLE-COVER",
                    format!(
                        "morph {morph:?} is both mapped and drop-listed in mapping {:?}",
                        self.name
                    ),
                ));
            }
            if !mapped && !dropped {
                return Err(IngestError::new(
                    "LMN-ING-UNMAPPED",
                    format!(
                        "mapping {:?} neither maps nor drop-lists profile morph {morph:?}",
                        self.name
                    ),
                ));
            }
        }
        for (source, target) in &self.morphs {
            if !profile.morphs.iter().any(|m| m == source) {
                return Err(IngestError::new(
                    "LMN-ING-UNKNOWN-JOINT",
                    format!(
                        "mapping {:?} maps morph {source:?}, which profile {} does not declare",
                        self.name, profile.name
                    ),
                ));
            }
            if rig.morph_index(target).is_none() {
                return Err(IngestError::new(
                    "LMN-ING-UNKNOWN-TARGET",
                    format!(
                        "mapping {:?} sends morph {source:?} to {target:?}, \
                         which rig {:?} does not carry",
                        self.name, rig.name
                    ),
                ));
            }
        }
        // The leg-length joints must exist on both sides.
        if profile.joint_index(&self.leg_length.source_hip).is_none()
            || profile.joint_index(&self.leg_length.source_ankle).is_none()
        {
            return Err(IngestError::new(
                "LMN-ING-UNKNOWN-JOINT",
                format!(
                    "mapping {:?} leg_length names source joints {:?}/{:?} not in profile {}",
                    self.name,
                    self.leg_length.source_hip,
                    self.leg_length.source_ankle,
                    profile.name
                ),
            ));
        }
        if rig.node_index(&self.leg_length.target_hip).is_none()
            || rig.node_index(&self.leg_length.target_ankle).is_none()
        {
            return Err(IngestError::new(
                "LMN-ING-UNKNOWN-TARGET",
                format!(
                    "mapping {:?} leg_length names rig nodes {:?}/{:?} not in rig {:?}",
                    self.name, self.leg_length.target_hip, self.leg_length.target_ankle, rig.name
                ),
            ));
        }
        // Root invariant: exactly one source joint lands on
        // the rig's root node (the effective root), and
        // every ancestor it has in the profile is
        // drop-listed — a mapped ancestor would tear the
        // chain the root translation rides on. MMD is the
        // shape that forces the general rule: its structural
        // root (全ての親) and グルーブ are dropped masters
        // and センター is the effective root.
        let rig_root = rig
            .nodes
            .iter()
            .find(|n| n.parent.is_none())
            .map(|n| n.id.as_str());
        let root_sources: Vec<&str> = self
            .joints
            .iter()
            .filter(|(_, target)| Some(target.as_str()) == rig_root)
            .map(|(source, _)| source.as_str())
            .collect();
        if root_sources.len() != 1 {
            return Err(IngestError::new(
                "LMN-ING-ROOT",
                format!(
                    "mapping {:?} sends {} source joints onto the rig root {:?}; \
                     exactly one effective root is required",
                    self.name,
                    root_sources.len(),
                    rig_root.unwrap_or("<none>")
                ),
            ));
        }
        let mut ancestor = profile
            .joint_index(root_sources[0])
            .and_then(|i| profile.joints[i].parent.as_deref());
        while let Some(name) = ancestor {
            if self.target_for(name).is_some() {
                return Err(IngestError::new(
                    "LMN-ING-ROOT",
                    format!(
                        "effective root {:?} has mapped ancestor {:?} in mapping {:?}; \
                         ancestors of the effective root must be drop-listed, \
                         never mapped",
                        root_sources[0], name, self.name
                    ),
                ));
            }
            ancestor = profile
                .joint_index(name)
                .and_then(|i| profile.joints[i].parent.as_deref());
        }
        Ok(())
    }

    /// The target node for a source joint, when mapped.
    pub fn target_for(&self, source_joint: &str) -> Option<&str> {
        self.joints
            .iter()
            .find(|(s, _)| s == source_joint)
            .map(|(_, t)| t.as_str())
    }

    /// The drop entry for a source joint, when dropped.
    pub fn drop_for(&self, source_joint: &str) -> Option<&DropEntry> {
        self.drop_joints.iter().find(|d| d.name == source_joint)
    }

    /// The target morph for a source morph, when mapped.
    pub fn morph_target_for(&self, source_morph: &str) -> Option<&str> {
        self.morphs
            .iter()
            .find(|(s, _)| s == source_morph)
            .map(|(_, t)| t.as_str())
    }

    /// The drop entry for a source morph, when dropped.
    pub fn morph_drop_for(&self, source_morph: &str) -> Option<&DropEntry> {
        self.drop_morphs.iter().find(|d| d.name == source_morph)
    }
}

fn pair_list(
    root: &serde_json::Map<String, Value>,
    field: &str,
) -> IngestResult<Vec<(String, String)>> {
    let obj = match root.get(field) {
        None => return Ok(Vec::new()),
        Some(Value::Object(o)) => o,
        Some(_) => return Err(malformed(format!("{field} is not an object"))),
    };
    let mut out = Vec::with_capacity(obj.len());
    for (k, v) in obj {
        match v.as_str() {
            Some(s) if !s.is_empty() => out.push((k.clone(), s.to_string())),
            _ => {
                return Err(malformed(format!(
                    "{field} entry {k:?} is not a non-empty string"
                )));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn drop_list(root: &serde_json::Map<String, Value>, field: &str) -> IngestResult<Vec<DropEntry>> {
    let arr = match root.get(field) {
        None => return Ok(Vec::new()),
        Some(Value::Array(a)) => a,
        Some(_) => return Err(malformed(format!("{field} is not an array"))),
    };
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        let obj = item
            .as_object()
            .ok_or_else(|| malformed(format!("{field} entry is not an object")))?;
        out.push(DropEntry {
            name: text_field(obj, "name")?,
            reason: text_field(obj, "reason")?,
        });
    }
    Ok(out)
}

// ---------------------------------------------------------------------
// Embedded Phase 0 documents of record: the reference rig and
// the four mappings onto it.
// ---------------------------------------------------------------------

const REFERENCE_RIG_JSON: &str = include_str!("../rigs/ingest-reference-rig.json");
const VALVE_MAPPING_JSON: &str = include_str!("../mappings/valve-biped.json");
const CMU_MAPPING_JSON: &str = include_str!("../mappings/cmu-bvh.json");
const MMD_MAPPING_JSON: &str = include_str!("../mappings/mmd-standard.json");
const MIXAMO_MAPPING_JSON: &str = include_str!("../mappings/mixamo.json");
const MOCAP_MAPPING_JSON: &str = include_str!("../mappings/mocap-canonical.json");

/// The reference rig document (a `lumen-rig/1` value): the
/// canonical humanoid the Phase 0 mappings target and the
/// control battery runs against.
pub fn reference_rig_value() -> Value {
    serde_json::from_str(REFERENCE_RIG_JSON).expect("embedded reference rig is valid JSON")
}

/// The reference rig, parsed.
pub fn reference_rig() -> Rig {
    Rig::from_value(&reference_rig_value()).expect("embedded reference rig validates")
}

/// The rig identity pin for the reference rig document:
/// SHA-256 of its canonical JSON form (the value a frozen
/// clip's `rig` field carries).
pub fn reference_rig_hash() -> String {
    lumen_engine::canonical::sha256_hex(
        lumen_engine::canonical::to_canonical_json(&reference_rig_value()).as_bytes(),
    )
}

/// Loads the registered mapping for a profile name (the
/// mapping onto the reference rig).
pub fn registered_mapping(profile_name: &str) -> IngestResult<Mapping> {
    let text = match profile_name {
        "valve-biped" => VALVE_MAPPING_JSON,
        "cmu-bvh" => CMU_MAPPING_JSON,
        "mmd-standard" => MMD_MAPPING_JSON,
        "mixamo" => MIXAMO_MAPPING_JSON,
        "mocap-canonical" => MOCAP_MAPPING_JSON,
        other => {
            return Err(IngestError::new(
                "LMN-ING-PROFILE-UNKNOWN",
                format!("no registered mapping for profile {other:?}"),
            ));
        }
    };
    Mapping::parse(text.as_bytes())
}
