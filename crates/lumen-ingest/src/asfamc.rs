//! ASF/AMC (Acclaim) native reader — format-ingest plan
//! Phase 2 (§1.4), the sibling reader for the CMU Motion
//! Capture Database's **native** distribution. BVH copies of
//! CMU material are third-party conversions; this reader
//! removes that transform between the estate and the data of
//! record.
//!
//! Conventions (the Phase 2 convention sheet, stated here
//! where the code enforces it):
//!
//! - ASF declares each bone's `direction` + `length` (the
//!   rest offset in the parent frame is their product), an
//!   `axis` rotation (angles + order token) defining the
//!   bone's local frame, its `dof` list, and optional
//!   `limits`. A bone's local rotation for AMC angles is
//!   the Acclaim conjugation **`C⁻¹ · M · C`**, where `C`
//!   is the axis rotation and `M` the rotation composed
//!   from the AMC values under the bone's declared axis
//!   order (first-named outermost — the core's Euler
//!   convention).
//! - AMC angles are in **degrees** (`:DEGREES`); the CMU
//!   corpus states `:units length 0.45`, and one ASF length
//!   unit is `0.0254 / 0.45` metres (the CMU FAQ's scale
//!   note: file value × (1/0.45) × 2.54 / 100). The
//!   generated profile computes `unit_meters` from the
//!   file's own `:units` line, never from a constant.
//! - AMC carries **no frame rate**. The CMU corpus was
//!   captured at 120 Hz; the reader assumes
//!   [`CMU_AMC_FRAME_TIME`] and the assumption is printed
//!   in every ingest record's loss census.
//! - ASF bone **limits are censused, not carried** (plan
//!   §1.4 named loss): the core does not enforce limits in
//!   clips. The census (per-bone limit pairs) is available
//!   from [`AsfSkeleton::limits_census`] and the ingest
//!   record names the class.
//!
//! The CMU corpus is an ingest **source**, never a
//! redistributable (CMU terms: the data itself may not be
//! resold, even in converted form). Nothing in this module
//! writes corpus data anywhere; readers return in-memory
//! models only.
//!
//! Ingest-law record (Decision 7): [`ingest_asfamc`] emits
//! the adapter-level record pinning both source files'
//! SHA-256, this adapter's identity, and the loss census.

use std::collections::HashMap;

use serde_json::{Value, json};

use lumen_engine::rig::Rig;

use crate::mapping::Mapping;
use crate::math::{EulerOrder, Quat, q_conj, q_from_euler, q_mul, q_rotate};
use crate::motion::{JointChannel, JointKey, RotationKey, SourceMotion};
use crate::profile::Profile;
use crate::retarget::{IngestOutput, IngestRequest, ingest};
use crate::{IngestError, IngestResult};

/// This adapter's identity + version, pinned into every
/// adapter-level ingest record (Decision 7).
pub const ASFAMC_ADAPTER_ID: &str = "lumen-ingest-asfamc/1";

/// Seconds per AMC frame under the CMU corpus convention
/// (120 Hz capture; AMC itself declares no rate).
pub const CMU_AMC_FRAME_TIME: f64 = 1.0 / 120.0;

/// Maximum bones in one ASF skeleton.
pub const ASF_BONES_MAX: usize = 512;
/// Maximum frames in one AMC motion.
pub const AMC_FRAMES_MAX: usize = 1_000_000;

fn asf_err(message: impl Into<String>) -> IngestError {
    IngestError::new("LMN-ING-ASFAMC", message)
}

/// One degree of freedom of an ASF bone (or of the root
/// order).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Dof {
    /// Rotation about X (`rx` / `RX`).
    Rx,
    /// Rotation about Y.
    Ry,
    /// Rotation about Z.
    Rz,
    /// Translation along X (`tx` / `TX`).
    Tx,
    /// Translation along Y.
    Ty,
    /// Translation along Z.
    Tz,
}

impl Dof {
    fn parse(token: &str) -> Option<Dof> {
        match token {
            "rx" | "RX" => Some(Dof::Rx),
            "ry" | "RY" => Some(Dof::Ry),
            "rz" | "RZ" => Some(Dof::Rz),
            "tx" | "TX" => Some(Dof::Tx),
            "ty" | "TY" => Some(Dof::Ty),
            "tz" | "TZ" => Some(Dof::Tz),
            _ => None,
        }
    }

    /// Axis index for rotation and translation dofs alike.
    fn axis(self) -> usize {
        match self {
            Dof::Rx | Dof::Tx => 0,
            Dof::Ry | Dof::Ty => 1,
            Dof::Rz | Dof::Tz => 2,
        }
    }

    fn is_rotation(self) -> bool {
        matches!(self, Dof::Rx | Dof::Ry | Dof::Rz)
    }
}

/// One bone of an ASF skeleton.
#[derive(Debug, Clone, PartialEq)]
pub struct AsfBone {
    /// The ASF `id` value.
    pub id: u64,
    /// Bone name (the AMC channel name).
    pub name: String,
    /// Unit direction of the bone in its parent's frame.
    pub direction: [f64; 3],
    /// Bone length in ASF units.
    pub length: f64,
    /// The bone-frame axis rotation angles (degrees),
    /// indexed by axis.
    pub axis_angles: [f64; 3],
    /// The axis rotation's declared order.
    pub axis_order: EulerOrder,
    /// Declared degrees of freedom, in AMC value order.
    pub dof: Vec<Dof>,
    /// Per-dof `(min, max)` limits in degrees, aligned with
    /// the rotation dofs; empty when the bone declares no
    /// limits. Censused, not carried (plan §1.4).
    pub limits: Vec<(f64, f64)>,
}

impl AsfBone {
    /// The rest offset in the parent frame: direction ×
    /// length, in ASF units.
    pub fn rest_offset(&self) -> [f64; 3] {
        [
            self.direction[0] * self.length,
            self.direction[1] * self.length,
            self.direction[2] * self.length,
        ]
    }

    /// The bone-frame rotation `C` as a quaternion.
    pub fn axis_quat(&self) -> Quat {
        q_from_euler(self.axis_order, self.axis_angles, true)
    }
}

/// A parsed ASF skeleton.
#[derive(Debug, Clone, PartialEq)]
pub struct AsfSkeleton {
    /// The ASF `:name` (e.g. `VICON`).
    pub name: String,
    /// The ASF `:version` token.
    pub version: String,
    /// The `:units length` scale from the file.
    pub length_scale: f64,
    /// True when `:units angle` is `deg` (the CMU corpus).
    pub angle_degrees: bool,
    /// The root's channel order (`:root order`).
    pub root_order: Vec<Dof>,
    /// The root's axis order (`:root axis`).
    pub root_axis_order: EulerOrder,
    /// The root's rest position (ASF units).
    pub root_position: [f64; 3],
    /// The root's rest orientation (degrees, by axis).
    pub root_orientation: [f64; 3],
    /// Bones by name.
    pub bones: Vec<AsfBone>,
    /// Parent bone name per bone (`None` = child of root),
    /// aligned with `bones` after [`AsfSkeleton::ordered`]
    /// sorting; parse stores parents in `parents`.
    pub parents: HashMap<String, Option<String>>,
    /// Children per parent name (`"root"` for the root),
    /// from the `:hierarchy` section.
    pub hierarchy: Vec<(String, Vec<String>)>,
}

impl AsfSkeleton {
    /// Metres per ASF length unit, from the file's own
    /// `:units length` scale: one unit is
    /// `0.0254 / length_scale` metres (CMU FAQ scale note).
    pub fn unit_meters(&self) -> f64 {
        0.0254 / self.length_scale
    }

    /// A bone by name.
    pub fn bone(&self, name: &str) -> Option<&AsfBone> {
        self.bones.iter().find(|b| b.name == name)
    }

    /// Bones in hierarchy order (parents precede children),
    /// for profile generation.
    pub fn ordered_bones(&self) -> Vec<&AsfBone> {
        let mut out: Vec<&AsfBone> = Vec::with_capacity(self.bones.len());
        let mut queue: Vec<&str> = vec!["root"];
        while let Some(parent) = queue.first().copied() {
            queue.remove(0);
            if let Some((_, children)) = self.hierarchy.iter().find(|(p, _)| p == parent) {
                for child in children {
                    if let Some(bone) = self.bone(child) {
                        out.push(bone);
                        queue.push(&bone.name);
                    }
                }
            }
        }
        out
    }

    /// The limits census: `(bone, dof, min, max)` rows for
    /// every declared limit. Censused, not carried.
    pub fn limits_census(&self) -> Vec<(String, Dof, f64, f64)> {
        let mut rows = Vec::new();
        for bone in &self.bones {
            let rotation_dofs: Vec<Dof> = bone
                .dof
                .iter()
                .copied()
                .filter(|d| d.is_rotation())
                .collect();
            for (dof, (min, max)) in rotation_dofs.iter().zip(bone.limits.iter()) {
                rows.push((bone.name.clone(), *dof, *min, *max));
            }
        }
        rows
    }
}

// ---------------------------------------------------------------------
// ASF parsing
// ---------------------------------------------------------------------

/// Parses ASF bytes into an [`AsfSkeleton`].
pub fn parse_asf(bytes: &[u8]) -> IngestResult<AsfSkeleton> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| asf_err("ASF file is not valid UTF-8 text"))?;
    let mut version = String::new();
    let mut name = String::new();
    let mut length_scale = 1.0;
    let mut angle_degrees = true;
    let mut root_order: Vec<Dof> = Vec::new();
    let mut root_axis_order = EulerOrder::Xyz;
    let mut root_position = [0.0; 3];
    let mut root_orientation = [0.0; 3];
    let mut bones: Vec<AsfBone> = Vec::new();
    let mut hierarchy: Vec<(String, Vec<String>)> = Vec::new();

    let mut section = String::new();
    let mut bone: Option<AsfBone> = None;
    let mut in_hierarchy = false;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(rest) = line.strip_prefix(':') {
            // Section headers for :version / :name carry
            // their value on the same line.
            let rest = rest.trim();
            let (head, tail) = match rest.split_once(char::is_whitespace) {
                Some((h, t)) => (h, t.trim()),
                None => (rest, ""),
            };
            section = head.to_string();
            match section.as_str() {
                "version" => version = tail.to_string(),
                "name" => name = tail.to_string(),
                _ => {}
            }
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        match section.as_str() {
            "version" => version = fields.first().copied().unwrap_or("").to_string(),
            "name" => name = fields.first().copied().unwrap_or("").to_string(),
            "units" => match fields.first().copied() {
                Some("length") => {
                    length_scale = parse_number(fields.get(1), "units length")?;
                }
                Some("angle") => {
                    angle_degrees = fields.get(1).copied() == Some("deg");
                }
                _ => {}
            },
            "root" => match fields.first().copied() {
                Some("order") => {
                    root_order = fields[1..]
                        .iter()
                        .map(|t| {
                            Dof::parse(t).ok_or_else(|| {
                                asf_err(format!("root order token {t:?} is not a dof"))
                            })
                        })
                        .collect::<IngestResult<Vec<_>>>()?;
                }
                Some("axis") => {
                    root_axis_order = fields
                        .get(1)
                        .and_then(|t| EulerOrder::parse(t))
                        .ok_or_else(|| asf_err("root axis order is missing or unparseable"))?;
                }
                Some("position") => {
                    root_position = parse_vec3(&fields, 1, "root position")?;
                }
                Some("orientation") => {
                    root_orientation = parse_vec3(&fields, 1, "root orientation")?;
                }
                _ => {}
            },
            "bonedata" => {
                if line == "begin" {
                    bone = Some(AsfBone {
                        id: 0,
                        name: String::new(),
                        direction: [0.0; 3],
                        length: 0.0,
                        axis_angles: [0.0; 3],
                        axis_order: EulerOrder::Xyz,
                        dof: Vec::new(),
                        limits: Vec::new(),
                    });
                } else if line == "end" {
                    let done = bone
                        .take()
                        .ok_or_else(|| asf_err("bonedata end without begin"))?;
                    if done.name.is_empty() {
                        return Err(asf_err("a bonedata block carries no name"));
                    }
                    if bones.iter().any(|b: &AsfBone| b.name == done.name) {
                        return Err(asf_err(format!("duplicate bone name {:?}", done.name)));
                    }
                    if bones.len() >= ASF_BONES_MAX {
                        return Err(asf_err(format!("skeleton exceeds {ASF_BONES_MAX} bones")));
                    }
                    bones.push(done);
                } else if let Some(current) = bone.as_mut() {
                    match fields.first().copied() {
                        Some("id") => {
                            current.id = fields
                                .get(1)
                                .and_then(|t| t.parse::<u64>().ok())
                                .ok_or_else(|| asf_err("bone id is missing or not an integer"))?;
                        }
                        Some("name") => {
                            current.name = fields.get(1).copied().unwrap_or("").to_string();
                        }
                        Some("direction") => {
                            current.direction = parse_vec3(&fields, 1, "bone direction")?;
                        }
                        Some("length") => {
                            current.length = parse_number(fields.get(1), "bone length")?;
                        }
                        Some("axis") => {
                            current.axis_angles = parse_vec3(&fields, 1, "bone axis")?;
                            current.axis_order = fields
                                .get(4)
                                .and_then(|t| EulerOrder::parse(t))
                                .ok_or_else(|| {
                                asf_err(format!(
                                    "bone {:?} axis order is missing or unparseable",
                                    current.name
                                ))
                            })?;
                        }
                        Some("dof") => {
                            current.dof = fields[1..]
                                .iter()
                                .map(|t| {
                                    Dof::parse(t).ok_or_else(|| {
                                        asf_err(format!("dof token {t:?} is not a dof"))
                                    })
                                })
                                .collect::<IngestResult<Vec<_>>>()?;
                        }
                        _ => {}
                    }
                } else if fields.first().copied() == Some("limits") || line.starts_with('(') {
                    // Handled below: limits lines follow the
                    // dof line, possibly on their own lines.
                }
                // Limits: a `limits` line followed by
                // `(min max)` pairs, on the same or following
                // lines. Collect every parenthesised pair
                // while inside a bone block after its dof.
                if let Some(current) = bone.as_mut()
                    && (line.contains('(') || fields.first().copied() == Some("limits"))
                {
                    for pair in parse_limit_pairs(line) {
                        current.limits.push(pair);
                    }
                }
            }
            "hierarchy" => {
                if line == "begin" {
                    in_hierarchy = true;
                } else if line == "end" {
                    in_hierarchy = false;
                } else if in_hierarchy && fields.len() >= 2 {
                    hierarchy.push((
                        fields[0].to_string(),
                        fields[1..].iter().map(|s| s.to_string()).collect(),
                    ));
                }
            }
            _ => {}
        }
    }
    if bones.is_empty() {
        return Err(asf_err("the ASF file declares no bones"));
    }
    if hierarchy.is_empty() {
        return Err(asf_err("the ASF file declares no hierarchy"));
    }
    let mut parents: HashMap<String, Option<String>> = HashMap::new();
    for (parent, children) in &hierarchy {
        for child in children {
            let parent_name = if parent == "root" {
                None
            } else {
                Some(parent.clone())
            };
            parents.insert(child.clone(), parent_name);
        }
    }
    for bone in &bones {
        if !parents.contains_key(&bone.name) {
            return Err(asf_err(format!(
                "bone {:?} does not appear in the hierarchy",
                bone.name
            )));
        }
    }
    Ok(AsfSkeleton {
        name,
        version,
        length_scale,
        angle_degrees,
        root_order,
        root_axis_order,
        root_position,
        root_orientation,
        bones,
        parents,
        hierarchy,
    })
}

fn parse_number(token: Option<&&str>, context: &str) -> IngestResult<f64> {
    token
        .and_then(|t| t.parse::<f64>().ok())
        .filter(|v| v.is_finite())
        .ok_or_else(|| asf_err(format!("{context} is missing or not a finite number")))
}

fn parse_vec3(fields: &[&str], start: usize, context: &str) -> IngestResult<[f64; 3]> {
    let mut out = [0.0; 3];
    for (i, slot) in out.iter_mut().enumerate() {
        *slot = parse_number(fields.get(start + i), context)?;
    }
    Ok(out)
}

fn parse_limit_pairs(line: &str) -> Vec<(f64, f64)> {
    let mut pairs = Vec::new();
    let mut rest = line;
    while let Some(open) = rest.find('(') {
        let after = &rest[open + 1..];
        let Some(close) = after.find(')') else { break };
        let nums: Vec<f64> = after[..close]
            .split_whitespace()
            .filter_map(|t| t.parse::<f64>().ok())
            .collect();
        if nums.len() == 2 {
            pairs.push((nums[0], nums[1]));
        }
        rest = &after[close + 1..];
    }
    pairs
}

// ---------------------------------------------------------------------
// Generated profile + mapping (per-subject, from the ASF itself)
// ---------------------------------------------------------------------

/// Bones the generated mapping carries onto the reference
/// rig, by ASF name. Everything else drops by name with an
/// authored reason ([`drop_reason`]).
fn core_target(name: &str) -> Option<&'static str> {
    match name {
        "lowerback" => Some("spine"),
        "thorax" => Some("chest"),
        "upperneck" => Some("neck"),
        "head" => Some("head"),
        "lclavicle" => Some("shoulder.L"),
        "lhumerus" => Some("upper_arm.L"),
        "lradius" => Some("lower_arm.L"),
        "lhand" => Some("hand.L"),
        "rclavicle" => Some("shoulder.R"),
        "rhumerus" => Some("upper_arm.R"),
        "rradius" => Some("lower_arm.R"),
        "rhand" => Some("hand.R"),
        "lfemur" => Some("upper_leg.L"),
        "ltibia" => Some("lower_leg.L"),
        "lfoot" => Some("foot.L"),
        "ltoes" => Some("toe.L"),
        "rfemur" => Some("upper_leg.R"),
        "rtibia" => Some("lower_leg.R"),
        "rfoot" => Some("foot.R"),
        "rtoes" => Some("toe.R"),
        _ => None,
    }
}

fn drop_reason(name: &str) -> &'static str {
    match name {
        "lhipjoint" | "rhipjoint" => {
            "offset-only hip joint with no dof in ASF; its rest offset still contributes to source forward kinematics"
        }
        "upperback" => {
            "intermediate back segment; the canonical rig carries one spine and one chest node"
        }
        "lowerneck" => "intermediate neck segment; the canonical rig carries one neck node",
        "lwrist" | "rwrist" => {
            "wrist segment folded into the hand channel's chain; the canonical rig carries one hand node per side"
        }
        "lfingers" | "rfingers" | "lthumb" | "rthumb" => {
            "finger/thumb chain; the canonical reference rig carries no finger nodes"
        }
        _ => "no counterpart on the canonical reference rig",
    }
}

/// The generated profile's name for one CMU subject.
pub fn profile_name(subject: &str) -> String {
    format!("cmu-asf-{subject}")
}

/// Builds the `lumen-ingest-profile/1` document for one ASF
/// skeleton: rest offsets are direction × length, rest
/// rotations identity (the Acclaim conjugation carries the
/// bone frames in the motion keys themselves), frame and
/// handedness as the CMU/Acclaim convention declares
/// (x = left, y = up, z = forward, right-handed — the same
/// declaration the registered `cmu-bvh` profile carries).
pub fn profile_document(skel: &AsfSkeleton, subject: &str) -> Value {
    // Standing-root anchor (transposition programme,
    // 2026-12-01): the ASF declares the root at the capture
    // origin while AMC root keys are absolute world positions
    // whose Y is the standing hip height. Anchoring the core's
    // root-displacement canonicalisation on the file origin
    // would lift every transposed character by its source hip
    // height; the profile therefore declares the root rest at
    // the STANDING position - the height at which the rest
    // skeleton's lowest joint touches the ground plane.
    let root_q = q_from_euler(skel.root_axis_order, skel.root_orientation, true);
    let mut rest_pos: HashMap<String, [f64; 3]> = HashMap::new();
    rest_pos.insert("root".to_string(), skel.root_position);
    for bone in skel.ordered_bones() {
        let parent = skel
            .parents
            .get(&bone.name)
            .cloned()
            .flatten()
            .unwrap_or_else(|| "root".to_string());
        let base = rest_pos[&parent];
        let off = q_rotate(root_q, bone.rest_offset());
        rest_pos.insert(
            bone.name.clone(),
            [base[0] + off[0], base[1] + off[1], base[2] + off[2]],
        );
    }
    let min_y = rest_pos
        .values()
        .map(|p| p[1])
        .fold(f64::INFINITY, f64::min);
    let lift = if min_y < 0.0 { -min_y } else { 0.0 };
    let root_rest = [
        skel.root_position[0],
        skel.root_position[1] + lift,
        skel.root_position[2],
    ];
    let mut joints: Vec<Value> = Vec::with_capacity(skel.bones.len() + 1);
    joints.push(json!({
        "name": "root",
        "parent": null,
        "class": "required",
        "rest_offset": root_rest,
        "rest_rotation": q_from_euler(skel.root_axis_order, skel.root_orientation, true),
    }));
    for bone in skel.ordered_bones() {
        joints.push(json!({
            "name": bone.name,
            "parent": skel.parents.get(&bone.name).cloned().flatten().unwrap_or_else(|| "root".to_string()),
            "class": if core_target(&bone.name).is_some() { "required" } else { "optional" },
            "rest_offset": bone.rest_offset(),
            "rest_rotation": [0, 0, 0, 1],
        }));
    }
    json!({
        "format": "lumen-ingest-profile/1",
        "name": profile_name(subject),
        "version": 1,
        "ecosystem": "CMU Motion Capture Database ASF skeleton (Acclaim), generated per subject",
        "frame": {"x": "left", "y": "up", "z": "forward", "handedness": "right"},
        "unit_meters": skel.unit_meters(),
        "segment_convention": "distal",
        "sources": [
            "Acclaim ASF/AMC format description (:bonedata direction/length/axis/dof/limits, :hierarchy)",
            "CMU Motion Capture Database FAQ scale note (metres = value * (1/length_scale) * 2.54 / 100)",
            "The subject's own ASF file (generated by lumen-ingest-asfamc/1)",
        ],
        "notes": "Generated per subject by lumen-ingest-asfamc/1. ASF bone limits are censused by the adapter, not carried in this profile (plan section 1.4 named loss).",
        "joints": joints,
        "morphs": [],
    })
}

/// Builds the generated mapping document (ASF profile →
/// ingest reference rig) for one subject's skeleton.
pub fn mapping_document(skel: &AsfSkeleton, subject: &str) -> Value {
    let mut joints = serde_json::Map::new();
    let mut drops: Vec<Value> = Vec::new();
    joints.insert("root".to_string(), json!("hips"));
    for bone in skel.ordered_bones() {
        match core_target(&bone.name) {
            Some(target) => {
                joints.insert(bone.name.clone(), json!(target));
            }
            None => {
                drops.push(json!({"name": bone.name, "reason": drop_reason(&bone.name)}));
            }
        }
    }
    json!({
        "format": "lumen-ingest-mapping/1",
        "name": format!("cmu-asf-{subject}->ingest-reference"),
        "source_profile": profile_name(subject),
        "source_profile_version": 1,
        "target_rig": "ingest-reference-rig",
        "leg_length": {
            // ASF profile joint positions are DISTAL: the
            // joint named by a bone sits at that bone's far
            // end. The hip joint therefore lives at
            // lhipjoint's position and the ankle at ltibia's
            // (knee-to-toe via lfemur/lfoot overstates the
            // root scale ~1.8x on CMU subject 02; measured
            // and corrected by the transposition programme,
            // 2026-12-01).
            "source_hip": "lhipjoint",
            "source_ankle": "ltibia",
            "target_hip": "upper_leg.L",
            "target_ankle": "foot.L",
        },
        "joints": joints,
        "drop_joints": drops,
        "morphs": {},
        "drop_morphs": [],
    })
}

// ---------------------------------------------------------------------
// AMC parsing
// ---------------------------------------------------------------------

/// Parses AMC bytes against a skeleton into profile space.
///
/// Bone rotations are emitted as quaternion keys carrying
/// the Acclaim conjugation `C⁻¹ · M · C` (see the module
/// docs), so no Euler ambiguity crosses the adapter seam.
/// The root channel carries translation (ASF units) plus
/// its rotation under the root's declared axis order.
/// Frame indices are the file's own frame numbers,
/// re-based to start at 0. An AMC line naming a bone the
/// skeleton does not declare refuses by name.
pub fn parse_amc(bytes: &[u8], skel: &AsfSkeleton) -> IngestResult<SourceMotion> {
    let text =
        std::str::from_utf8(bytes).map_err(|_| asf_err("AMC file is not valid UTF-8 text"))?;
    // Per-channel key accumulation: (frame, translation,
    // rotation) per joint name, in file order.
    let mut channels: HashMap<String, Vec<JointKey>> = HashMap::new();
    let mut order: Vec<String> = Vec::new();
    let mut current_frame: Option<i64> = None;
    let mut first_frame: Option<i64> = None;
    let mut frame_count: usize = 0;
    for raw_line in text.lines() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with(':') {
            continue;
        }
        let fields: Vec<&str> = line.split_whitespace().collect();
        // A lone integer opens a new frame.
        if fields.len() == 1
            && let Ok(frame) = fields[0].parse::<i64>()
        {
            if let Some(prev) = current_frame
                && frame <= prev
            {
                return Err(asf_err(format!(
                    "AMC frame numbers are not strictly increasing ({prev} then {frame})"
                )));
            }
            first_frame.get_or_insert(frame);
            current_frame = Some(frame);
            frame_count += 1;
            if frame_count > AMC_FRAMES_MAX {
                return Err(asf_err(format!("AMC exceeds {AMC_FRAMES_MAX} frames")));
            }
            continue;
        }
        let frame = current_frame
            .ok_or_else(|| asf_err("AMC carries channel data before the first frame number"))?;
        let name = fields[0];
        let values: Vec<f64> = fields[1..]
            .iter()
            .map(|t| {
                t.parse::<f64>()
                    .ok()
                    .filter(|v| v.is_finite())
                    .ok_or_else(|| {
                        asf_err(format!(
                            "AMC value {t:?} for {name:?} is not a finite number"
                        ))
                    })
            })
            .collect::<IngestResult<Vec<_>>>()?;
        let key = if name == "root" {
            if values.len() != skel.root_order.len() {
                return Err(asf_err(format!(
                    "root line carries {} values, the root order declares {}",
                    values.len(),
                    skel.root_order.len()
                )));
            }
            let mut translation = [0.0; 3];
            let mut angles = [0.0; 3];
            for (dof, value) in skel.root_order.iter().zip(values.iter()) {
                if dof.is_rotation() {
                    angles[dof.axis()] = *value;
                } else {
                    translation[dof.axis()] = *value;
                }
            }
            JointKey {
                frame: frame - first_frame.expect("frame seen"),
                translation: Some(translation),
                rotation: Some(RotationKey::Quat(q_from_euler(
                    skel.root_axis_order,
                    angles,
                    true,
                ))),
            }
        } else {
            let bone = skel.bone(name).ok_or_else(|| {
                IngestError::new(
                    "LMN-ING-UNKNOWN-JOINT",
                    format!(
                        "AMC channel {name:?} names a bone the ASF skeleton does not declare; refusing rather than dropping it silently"
                    ),
                )
            })?;
            if values.len() != bone.dof.len() {
                return Err(asf_err(format!(
                    "bone {name:?} line carries {} values, its dof declares {}",
                    values.len(),
                    bone.dof.len()
                )));
            }
            let mut angles = [0.0; 3];
            let mut translation = [0.0; 3];
            let mut has_translation = false;
            for (dof, value) in bone.dof.iter().zip(values.iter()) {
                if dof.is_rotation() {
                    angles[dof.axis()] = *value;
                } else {
                    translation[dof.axis()] = *value;
                    has_translation = true;
                }
            }
            let m = q_from_euler(bone.axis_order, angles, true);
            let c = bone.axis_quat();
            let local = q_mul(q_mul(q_conj(c), m), c);
            JointKey {
                frame: frame - first_frame.expect("frame seen"),
                translation: if has_translation {
                    Some(translation)
                } else {
                    None
                },
                rotation: Some(RotationKey::Quat(local)),
            }
        };
        if !channels.contains_key(name) {
            order.push(name.to_string());
        }
        channels.entry(name.to_string()).or_default().push(key);
    }
    if frame_count == 0 {
        return Err(asf_err("the AMC file carries no frames"));
    }
    let mut joints: Vec<JointChannel> = Vec::with_capacity(order.len());
    for name in order {
        joints.push(JointChannel {
            joint: name.clone(),
            keys: channels.remove(&name).expect("channel present"),
        });
    }
    Ok(SourceMotion {
        profile: String::new(), // set by ingest_asfamc from the generated profile
        frame_time: CMU_AMC_FRAME_TIME,
        joints,
        morphs: Vec::new(),
    })
}

// ---------------------------------------------------------------------
// Full ingest
// ---------------------------------------------------------------------

/// Full ASF/AMC ingest for one CMU subject: generate the
/// profile + mapping from the ASF, parse the AMC, retarget,
/// and emit the frozen clip plus the Decision-7 adapter
/// record (both source hashes pinned; ASF limits named as
/// a censused-not-carried loss; the 120 Hz frame-rate
/// assumption named).
pub fn ingest_asfamc(
    asf_bytes: &[u8],
    amc_bytes: &[u8],
    subject: &str,
    rig: &Rig,
    rig_document: &Value,
    request: &IngestRequest,
) -> IngestResult<(IngestOutput, Value, Profile, Mapping)> {
    let skel = parse_asf(asf_bytes)?;
    if !skel.angle_degrees {
        return Err(asf_err(
            "ASF declares a non-degree angle unit; the CMU corpus is degrees and this reader refuses other units by name",
        ));
    }
    let profile = Profile::from_value(&profile_document(&skel, subject))?;
    let mapping = Mapping::from_value(&mapping_document(&skel, subject))?;
    let mut motion = parse_amc(amc_bytes, &skel)?;
    motion.profile = profile.name.clone();
    let output = ingest(&profile, &mapping, rig, rig_document, &motion, request)?;
    let limits = skel.limits_census();
    let mut record = output.record.to_value();
    let object = record.as_object_mut().expect("core record is an object");
    object.insert("format_adapter".to_string(), json!(ASFAMC_ADAPTER_ID));
    object.insert(
        "source_files".to_string(),
        json!([
            {"role": "asf", "sha256": lumen_engine::canonical::sha256_hex(asf_bytes)},
            {"role": "amc", "sha256": lumen_engine::canonical::sha256_hex(amc_bytes)},
        ]),
    );
    object.insert(
        "asf_limits_census".to_string(),
        json!({
            "carried": false,
            "rows": limits.len(),
            "bones_with_limits": limits.iter().map(|(b, _, _, _)| b.clone()).collect::<std::collections::BTreeSet<_>>().len(),
        }),
    );
    let losses = object
        .get_mut("losses")
        .and_then(Value::as_array_mut)
        .expect("core record carries a losses array");
    losses.push(json!(
        "asf/amc: ASF bone limits censused, not carried (the core does not enforce limits in clips)"
    ));
    losses.push(json!(
        "asf/amc: AMC declares no frame rate; the CMU 120 Hz capture convention is assumed (frame_time = 1/120 s)"
    ));
    losses.push(json!(
        "asf/amc: no morph channels exist in ASF/AMC; none carried"
    ));
    Ok((output, record, profile, mapping))
}
