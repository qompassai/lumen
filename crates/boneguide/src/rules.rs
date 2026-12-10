//! The transformation rules of the mechanism as pure functions.
//!
//! Each function names the original `bones.py` / `utils.py` /
//! `operators.py` function it ports. Error strings mirror the
//! original's `RuntimeError` messages verbatim where the original
//! raises; refusals the original does not have are marked as such.

use crate::spec::{Axis, CustomShape, ExistingBone, Side, SidePosition, SidePreset, side_preset};
use crate::vec::{
    CONNECT_RATIO, CONTROL_SCALE_RATIO, EPSILON, EPSILON_SQ, Vec3, chain_length,
    closest_halfway_point_index, plane_normal_from_axis, project_direction_to_plane,
    safe_perpendicular,
};
use std::fmt;

/// A build refusal. The display text mirrors the original's error
/// strings where the original raises one.
#[derive(Debug, Clone, PartialEq)]
pub enum BuildError {
    /// `boneBasis`: "Primary and secondary axes must be different".
    SameAxes,
    /// `generateBoneChain` with an explicit name list of wrong size.
    NameCountMismatch,
    /// A named bone is not in the snapshot.
    BoneNotFound(String),
    /// `orientExistingBoneChain`, segment style.
    InvalidSegmentPointCount,
    /// `orientExistingBoneChain`, joint style.
    InvalidJointPointCount,
    /// `applySideNames` / `siblingNamesForSource` with an unknown label.
    InvalidSideIdentifier(String),
    /// `guideSideLabels` with an unknown preset identifier.
    InvalidSidePreset(String),
    /// Commit: the two symmetry chains disagree in bone count.
    SymmetryCountMismatch,
    /// `linkSymmetryBones` with a missing bone.
    SymmetryBoneNotFound,
    /// `symmetrySiblingBoneNames`: some but not all bones are linked.
    IncompleteSiblingIds,
    /// `symmetrySiblingBoneNames`: a source bone carries no own id.
    MissingSourceId,
    /// `symmetrySiblingBoneNames`: the sibling id resolves to no bone
    /// (or back to the source bone itself).
    SiblingUnresolved,
    /// `symmetrySiblingBoneNames`: two sources resolve to one sibling.
    SiblingDuplicated,
    /// `symmetrySiblingBoneNames`: the link is not reciprocal.
    SiblingPartial,
    /// `symmetrySiblingBoneNames`: siblings form no matching chain.
    SiblingHierarchy,
    /// Commit warning, surfaced as a refusal: the guide lies on the
    /// mirror plane, so symmetry cannot apply.
    GuideOnSymmetryPlane,
    /// Commit warning, surfaced as a refusal: the source chain's
    /// parent has no symmetric counterpart.
    SymmetryParentUnresolved,
    /// Port-only refusal: a selected bone set is not one chain.
    InvalidChain(&'static str),
    /// Port-only refusal: orient mode without target bones.
    NoTargets,
    /// Port-only refusal: `build` called on a detect-mode guide.
    WrongMode,
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            BuildError::SameAxes => {
                write!(f, "Primary and secondary axes must be different")
            }
            BuildError::NameCountMismatch => {
                write!(f, "Generated bone name count does not match the chain")
            }
            BuildError::BoneNotFound(name) => write!(f, "Bone not found: {name}"),
            BuildError::InvalidSegmentPointCount => {
                write!(f, "Invalid +Y guide point count")
            }
            BuildError::InvalidJointPointCount => {
                write!(f, "Invalid joint-style guide point count")
            }
            BuildError::InvalidSideIdentifier(label) => {
                write!(f, "Invalid side identifier: {label}")
            }
            BuildError::InvalidSidePreset(id) => {
                write!(f, "Invalid side identifier preset: {id}")
            }
            BuildError::SymmetryCountMismatch => {
                write!(f, "Symmetric chain bone count mismatch")
            }
            BuildError::SymmetryBoneNotFound => write!(f, "Symmetry bone not found"),
            BuildError::IncompleteSiblingIds => write!(f, "Incomplete sibling IDs"),
            BuildError::MissingSourceId => write!(f, "Missing source Bone Guide ID"),
            BuildError::SiblingUnresolved => {
                write!(f, "Sibling Bone Guide ID cannot be resolved")
            }
            BuildError::SiblingDuplicated => {
                write!(f, "Sibling Bone Guide ID is duplicated")
            }
            BuildError::SiblingPartial => {
                write!(f, "Sibling Bone Guide link is only matching partially")
            }
            BuildError::SiblingHierarchy => {
                write!(f, "Sibling bones are not one matching hierarchy")
            }
            BuildError::GuideOnSymmetryPlane => {
                write!(
                    f,
                    "Symmetry requires the chain to be off the selected symmetry plane"
                )
            }
            BuildError::SymmetryParentUnresolved => {
                // The original string, including its spelling.
                write!(f, "The parent bone has no symmetric silbling")
            }
            BuildError::InvalidChain(reason) => write!(f, "Invalid bone chain: {reason}"),
            BuildError::NoTargets => write!(f, "No target bones"),
            BuildError::WrongMode => write!(f, "Guide mode is not buildable"),
        }
    }
}

impl std::error::Error for BuildError {}

/// The original's up-vector entry normalisation (`generateBoneChain`
/// / `orientExistingBoneChain`): Blender-normalise, then fall back to
/// +Z when the result is degenerate.
pub fn normalize_up(up: Vec3) -> Vec3 {
    let normalised = up.normalized();
    if normalised.length_squared() < EPSILON_SQ {
        Vec3::Z
    } else {
        normalised.normalized()
    }
}

/// The operator's `setBend`: interpolate every interior reference
/// point between its projection onto the Start–End line (Bend 0) and
/// its full-shape position (Bend 1). Start and End never move. The
/// value is clamped to `[0, 1]` exactly like the original.
pub fn bend_points(reference: &[Vec3], bend: f64) -> Vec<Vec3> {
    let bend = bend.clamp(0.0, 1.0);
    if reference.len() < 2 {
        return reference.to_vec();
    }
    let start = reference[0];
    let end = reference[reference.len() - 1];
    let axis = end.sub(start);
    let denom = axis.length_squared();
    reference
        .iter()
        .enumerate()
        .map(|(i, point)| {
            if i == 0 || i == reference.len() - 1 {
                return *point;
            }
            let projection = if denom > EPSILON_SQ {
                let t = point.sub(start).dot(axis) / denom;
                start.add(axis.scale(t))
            } else {
                start
            };
            projection.add(point.sub(projection).scale(bend))
        })
        .collect()
}

/// `boneBasis`: the right-handed orthonormal basis whose primary row
/// follows the chain direction and whose secondary row follows the
/// up direction projected perpendicular to the chain. Rows are
/// returned as `[X, Y, Z]`.
pub fn bone_basis(
    primary: Axis,
    secondary: Axis,
    chain_local: Vec3,
    up_local: Vec3,
) -> Result<[Vec3; 3], BuildError> {
    if primary.name == secondary.name {
        return Err(BuildError::SameAxes);
    }
    let chain = if chain_local.length_squared() < EPSILON_SQ {
        Vec3::Y
    } else {
        chain_local.normalized()
    };
    let up =
        project_direction_to_plane(up_local, chain).unwrap_or_else(|| safe_perpendicular(chain));
    let mut rows = [Vec3::ZERO; 3];
    rows[primary.index()] = chain.scale(primary.sign);
    rows[secondary.index()] = up.scale(secondary.sign);
    // The remaining axis is the cross product of the two assigned
    // rows, in the cyclic order the original uses.
    let missing = 3 - primary.index() - secondary.index();
    rows[missing] = match missing {
        2 => rows[0].cross(rows[1]), // Z = X x Y
        0 => rows[1].cross(rows[2]), // X = Y x Z
        _ => rows[2].cross(rows[0]), // Y = Z x X
    };
    for row in rows.iter_mut() {
        if row.length_squared() < EPSILON_SQ {
            *row = safe_perpendicular(chain);
        } else {
            *row = row.normalized();
        }
    }
    Ok(rows)
}

/// The final bone basis the original's roll assignment produces:
/// Y is the bone's own direction, Z is the desired Z projected
/// perpendicular to Y (the roll equation's exact solution), and
/// X = Y × Z completes the right-handed frame. Mirrors
/// `setBoneRollFromDesiredZ`; its degenerate-bone early return is
/// unreachable for bones the chain rules produce (their length is
/// always above EPSILON), and maps to the identity frame here.
pub fn final_basis(desired_z: Vec3, head: Vec3, tail: Vec3) -> (Vec3, Vec3, Vec3) {
    let yv = tail.sub(head);
    if yv.length_squared() < EPSILON_SQ {
        return (Vec3::X, Vec3::Y, Vec3::Z);
    }
    let y = yv.normalized();
    let z = project_direction_to_plane(desired_z, y).unwrap_or_else(|| safe_perpendicular(y));
    let x = y.cross(z);
    (x, y, z)
}

/// `boneLocalAxis`: a snapshot bone's local axis in armature space,
/// with the unit-axis fallback for degenerate vectors.
pub fn bone_local_axis(bone: &ExistingBone, name: char) -> Vec3 {
    let (result, unit) = match name {
        'X' => (bone.basis_x, Vec3::X),
        'Y' => (bone.tail.sub(bone.head), Vec3::Y),
        _ => (bone.basis_z, Vec3::Z),
    };
    if result.length_squared() < EPSILON_SQ {
        unit
    } else {
        result.normalized()
    }
}

/// `averageAlignedVectors`: sign-aligned normalised average.
pub fn average_aligned_vectors(vectors: &[Vec3]) -> Option<Vec3> {
    let valid: Vec<Vec3> = vectors
        .iter()
        .filter(|v| v.length_squared() >= EPSILON_SQ)
        .map(|v| v.normalized())
        .collect();
    let reference = *valid.first()?;
    let mut result = Vec3::ZERO;
    for vector in &valid {
        result = if vector.dot(reference) >= 0.0 {
            result.add(*vector)
        } else {
            result.sub(*vector)
        };
    }
    if result.length_squared() < EPSILON_SQ {
        return Some(reference);
    }
    Some(result.normalized())
}

/// `planeNormalFromPoints`.
pub fn plane_normal_from_points(points: &[Vec3]) -> Option<Vec3> {
    let center = closest_halfway_point_index(points)?;
    let axis = points[points.len() - 1].sub(points[0]);
    if axis.length_squared() < EPSILON_SQ {
        return None;
    }
    plane_normal_from_axis(axis.normalized(), points[center].sub(points[0]))
}

/// `getPrimaryAxis`: the signed local axis following the chain's
/// head-to-head direction, scored by mean absolute alignment; Y wins
/// ties; the sign is the mean signed alignment's.
pub fn primary_axis(ordered: &[&ExistingBone]) -> Axis {
    let mut alignments: [Vec<f64>; 3] = [Vec::new(), Vec::new(), Vec::new()];
    for pair in ordered.windows(2) {
        let (bone, child) = (pair[0], pair[1]);
        let chain_vector = child.head.sub(bone.head);
        if chain_vector.length_squared() < EPSILON_SQ {
            continue;
        }
        let chain_vector = chain_vector.normalized();
        for (slot, name) in alignments.iter_mut().zip(['X', 'Y', 'Z']) {
            slot.push(bone_local_axis(bone, name).dot(chain_vector));
        }
    }
    let mut best: Option<(usize, f64, bool)> = None;
    for (index, values) in alignments.iter().enumerate() {
        let score = values.iter().map(|v| v.abs()).sum::<f64>() / (values.len().max(1) as f64);
        let is_y = index == 1;
        let replace = match best {
            None => true,
            Some((_, best_score, best_y)) => (score, is_y) > (best_score, best_y),
        };
        if replace {
            best = Some((index, score, is_y));
        }
    }
    let (index, _, _) = best.expect("three axes always scored");
    let values = &alignments[index];
    let signed_average = if values.is_empty() {
        1.0
    } else {
        values.iter().sum::<f64>() / values.len() as f64
    };
    Axis {
        name: ['X', 'Y', 'Z'][index],
        sign: if signed_average >= 0.0 { 1.0 } else { -1.0 },
    }
}

/// `getSecondaryAxis`: the signed secondary axis and the up vector it
/// implies, from the guide plane normal when the guide is bent, else
/// from the bones' averaged current orientation.
pub fn secondary_axis(
    ordered: &[&ExistingBone],
    primary: Axis,
    guide_points: &[Vec3],
) -> (Axis, Vec3) {
    let axes: Vec<char> = ['X', 'Y', 'Z']
        .into_iter()
        .filter(|name| *name != primary.name)
        .collect();
    let preferred = if primary.name == 'Y' { 'Z' } else { 'Y' };
    if let Some(normal) = plane_normal_from_points(guide_points) {
        let mut best: Option<(char, f64, f64)> = None;
        for name in &axes {
            let dots: Vec<f64> = ordered
                .iter()
                .map(|bone| bone_local_axis(bone, *name).dot(normal))
                .collect();
            let denom = (dots.len().max(1)) as f64;
            let score = dots.iter().map(|d| d.abs()).sum::<f64>() / denom;
            let signed = dots.iter().sum::<f64>() / denom;
            let replace = match best {
                None => true,
                Some((best_name, best_score, _)) => {
                    (score, *name == preferred) > (best_score, best_name == preferred)
                }
            };
            if replace {
                best = Some((*name, score, signed));
            }
        }
        let (name, _, signed) = best.expect("two candidate axes");
        return (
            Axis {
                name,
                sign: if signed >= 0.0 { 1.0 } else { -1.0 },
            },
            normal,
        );
    }
    let name = if axes.contains(&preferred) {
        preferred
    } else {
        axes[0]
    };
    let vectors: Vec<Vec3> = ordered
        .iter()
        .map(|bone| bone_local_axis(bone, name))
        .collect();
    let positive = average_aligned_vectors(&vectors).unwrap_or(match name {
        'X' => Vec3::X,
        'Y' => Vec3::Y,
        _ => Vec3::Z,
    });
    (Axis { name, sign: 1.0 }, positive)
}

/// `getChainEndPoint`: the point one last-bone-length past the last
/// bone's head along its signed primary axis.
pub fn chain_end_point(ordered: &[&ExistingBone], primary: Axis) -> Vec3 {
    let last = ordered[ordered.len() - 1];
    let direction = bone_local_axis(last, primary.name).scale(primary.sign);
    let length = last.length().max(EPSILON);
    last.head.add(direction.scale(length))
}

// ----------------------------------------------------------------------
// Naming: the 18 side-identifier presets
// ----------------------------------------------------------------------

/// The parsed form of a recognised side label in a bone name
/// (`sideLabelInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct SideInfo {
    pub base_name: String,
    pub label: String,
    pub left_label: String,
    pub right_label: String,
    pub position: SidePosition,
    pub side: Side,
}

/// Suffix pairs in preset order, then prefix pairs (`sideLabelInfo`:
/// suffixes have priority over prefixes).
fn side_pairs(position: SidePosition) -> Vec<(&'static str, &'static str)> {
    crate::spec::SIDE_PRESETS
        .iter()
        .filter(|p| p.position == position)
        .map(|p| (p.left, p.right))
        .collect()
}

/// `sideLabelInfo`: recognise a side label in a bone name.
pub fn side_label_info(name: &str) -> Option<SideInfo> {
    for (left, right) in side_pairs(SidePosition::Suffix) {
        for (side, label) in [(Side::Left, left), (Side::Right, right)] {
            if let Some(base) = name.strip_suffix(label) {
                return Some(SideInfo {
                    base_name: base.to_string(),
                    label: label.to_string(),
                    left_label: left.to_string(),
                    right_label: right.to_string(),
                    position: SidePosition::Suffix,
                    side,
                });
            }
        }
    }
    for (left, right) in side_pairs(SidePosition::Prefix) {
        for (side, label) in [(Side::Left, left), (Side::Right, right)] {
            if let Some(base) = name.strip_prefix(label) {
                return Some(SideInfo {
                    base_name: base.to_string(),
                    label: label.to_string(),
                    left_label: left.to_string(),
                    right_label: right.to_string(),
                    position: SidePosition::Prefix,
                    side,
                });
            }
        }
    }
    None
}

/// `sideForLabel`: which side a label identifies, if it is known.
pub fn side_for_label(label: &str) -> Option<Side> {
    for position in [SidePosition::Suffix, SidePosition::Prefix] {
        for (left, right) in side_pairs(position) {
            if label == left {
                return Some(Side::Left);
            }
            if label == right {
                return Some(Side::Right);
            }
        }
    }
    None
}

/// `sidePositionForLabel`.
pub fn side_position_for_label(label: &str) -> Option<SidePosition> {
    for position in [SidePosition::Suffix, SidePosition::Prefix] {
        for (left, right) in side_pairs(position) {
            if label == left || label == right {
                return Some(position);
            }
        }
    }
    None
}

/// `sideName`: assemble a bone name from base + label.
pub fn side_name(base: &str, label: &str, position: SidePosition) -> String {
    if label.is_empty() {
        return base.to_string();
    }
    match position {
        SidePosition::Prefix => format!("{label}{base}"),
        SidePosition::Suffix => format!("{base}{label}"),
    }
}

/// `uniqueSideName`: the first unused name; collisions number the
/// base (`Bone.001`) keeping the label in place.
pub fn unique_side_name(
    existing: &[String],
    base: &str,
    label: &str,
    position: SidePosition,
) -> String {
    let candidate = side_name(base, label, position);
    if !existing.iter().any(|name| name == &candidate) {
        return candidate;
    }
    let mut index = 1usize;
    loop {
        let numbered = format!("{base}.{index:03}");
        let candidate = side_name(&numbered, label, position);
        if !existing.iter().any(|name| name == &candidate) {
            return candidate;
        }
        index += 1;
    }
}

/// Blender's own name uniquification (what `edit_bones.new` does):
/// the name itself, else `name.001`, `name.002`, ... first free.
pub fn blender_uniquify(existing: &[String], candidate: &str) -> String {
    if !existing.iter().any(|name| name == candidate) {
        return candidate.to_string();
    }
    let mut index = 1usize;
    loop {
        let numbered = format!("{candidate}.{index:03}");
        if !existing.iter().any(|name| name == &numbered) {
            return numbered;
        }
        index += 1;
    }
}

/// `applySideNames` over a mutable name space: rename the target
/// bones to the requested side, keeping any recognised label family
/// and position, and return the new names in target order.
pub fn apply_side_names(
    names: &mut Vec<String>,
    targets: &[String],
    side_label: &str,
) -> Result<Vec<String>, BuildError> {
    let requested = side_for_label(side_label)
        .ok_or_else(|| BuildError::InvalidSideIdentifier(side_label.to_string()))?;
    let default_position = side_position_for_label(side_label)
        .ok_or_else(|| BuildError::InvalidSideIdentifier(side_label.to_string()))?;
    for target in targets {
        if !names.iter().any(|name| name == target) {
            return Err(BuildError::BoneNotFound(target.clone()));
        }
    }
    let mut result = Vec::with_capacity(targets.len());
    for target in targets {
        let old = target.clone();
        if let Some(pos) = names.iter().position(|name| name == &old) {
            names.remove(pos);
        }
        let (base, label, position) = match side_label_info(&old) {
            None => (old.clone(), side_label.to_string(), default_position),
            Some(info) => {
                let label = if requested == Side::Left {
                    info.left_label.clone()
                } else {
                    info.right_label.clone()
                };
                (info.base_name.clone(), label, info.position)
            }
        };
        let new_name = unique_side_name(names, &base, &label, position);
        names.push(new_name.clone());
        result.push(new_name);
    }
    Ok(result)
}

/// `siblingNamesForSource`: mirrored names for the sibling chain,
/// against the occupied set, accumulating as names are minted.
pub fn sibling_names_for_source(
    occupied: &[String],
    source_names: &[String],
    sibling_label: &str,
) -> Result<Vec<String>, BuildError> {
    let requested = side_for_label(sibling_label)
        .ok_or_else(|| BuildError::InvalidSideIdentifier(sibling_label.to_string()))?;
    let default_position = side_position_for_label(sibling_label)
        .ok_or_else(|| BuildError::InvalidSideIdentifier(sibling_label.to_string()))?;
    let mut occupied = occupied.to_vec();
    let mut result = Vec::with_capacity(source_names.len());
    for source in source_names {
        let (base, label, position) = match side_label_info(source) {
            None => (source.clone(), sibling_label.to_string(), default_position),
            Some(info) => {
                let label = if requested == Side::Left {
                    info.left_label.clone()
                } else {
                    info.right_label.clone()
                };
                (info.base_name.clone(), label, info.position)
            }
        };
        let name = unique_side_name(&occupied, &base, &label, position);
        occupied.push(name.clone());
        result.push(name);
    }
    Ok(result)
}

/// `siblingNamesPreservingSide`: sibling names for Y/Z symmetry —
/// existing labels are preserved exactly; only collisions number.
pub fn sibling_names_preserving_side(occupied: &[String], source_names: &[String]) -> Vec<String> {
    let mut occupied = occupied.to_vec();
    let mut result = Vec::with_capacity(source_names.len());
    for source in source_names {
        let (base, label, position) = match side_label_info(source) {
            None => (source.clone(), String::new(), SidePosition::Suffix),
            Some(info) => (info.base_name.clone(), info.label.clone(), info.position),
        };
        let name = unique_side_name(&occupied, &base, &label, position);
        occupied.push(name.clone());
        result.push(name);
    }
    result
}

/// `guideSideLabels`: (source, sibling) labels for X symmetry from
/// the guide point with the greatest |x| — local +X is the left side.
/// An unknown preset identifier is the original's `ValueError`,
/// surfaced here as the matching refusal.
pub fn guide_side_labels(points: &[Vec3], preset: &SidePreset) -> (String, String) {
    let left = preset.left.to_string();
    let right = preset.right.to_string();
    if points.is_empty() {
        return (left, right);
    }
    // Python `max` keeps the first maximal point.
    let mut side_point = points[0];
    for point in &points[1..] {
        if point.x.abs() > side_point.x.abs() {
            side_point = *point;
        }
    }
    if side_point.x >= 0.0 {
        (left, right)
    } else {
        (right, left)
    }
}

/// Resolve a preset identifier or refuse (`guideSideLabels`'s
/// `ValueError`, as a build error).
pub fn require_preset(identifier: &str) -> Result<&'static SidePreset, BuildError> {
    side_preset(identifier).ok_or_else(|| BuildError::InvalidSidePreset(identifier.to_string()))
}

// ----------------------------------------------------------------------
// Symmetry geometry and identity
// ----------------------------------------------------------------------

/// `guideIsOnSymmetryPlane`.
pub fn guide_on_symmetry_plane(points: &[Vec3], axis: char) -> bool {
    if points.is_empty() {
        return true;
    }
    let index = Axis {
        name: axis,
        sign: 1.0,
    }
    .index();
    let tolerance = (chain_length(points) * CONNECT_RATIO).max(EPSILON);
    points
        .iter()
        .map(|p| p.coord(index).abs())
        .fold(0.0f64, f64::max)
        <= tolerance
}

/// `boneIsOnSymmetryPlane`.
pub fn bone_on_symmetry_plane(bone: &ExistingBone, axis: char) -> bool {
    let index = Axis {
        name: axis,
        sign: 1.0,
    }
    .index();
    let tolerance = (bone.length() * CONNECT_RATIO).max(EPSILON);
    bone.head.coord(index).abs() <= tolerance && bone.tail.coord(index).abs() <= tolerance
}

/// The mirrored guide data (`mirrorGuideForSymmetry`).
#[derive(Debug, Clone, PartialEq)]
pub struct MirrorData {
    pub points: Vec<Vec3>,
    pub up: Vec3,
    pub primary: Axis,
    pub secondary: Axis,
    pub joint_end: Option<Vec3>,
}

/// `mirrorGuideForSymmetry` in local space: negate the mirror
/// coordinate of every bone head and of the logical chain end, flip
/// both axis signs, and re-express the end as a sibling point (when
/// the sibling primary is +Y) or as the sibling joint endpoint.
pub fn mirror_guide(
    points: &[Vec3],
    up: Vec3,
    primary: Axis,
    secondary: Axis,
    axis: char,
) -> MirrorData {
    let index = Axis {
        name: axis,
        sign: 1.0,
    }
    .index();
    let (mut heads, mut logical_end) = if primary.is_segment_style() {
        let heads: Vec<Vec3> = points[..points.len().saturating_sub(1)].to_vec();
        (heads, points.last().copied())
    } else {
        let logical_end = if points.len() >= 2 {
            let incoming = points[points.len() - 1].sub(points[points.len() - 2]);
            Some(points[points.len() - 1].add(incoming))
        } else {
            None
        };
        (points.to_vec(), logical_end)
    };
    for point in heads.iter_mut() {
        *point = point.with_coord(index, -point.coord(index));
    }
    if let Some(end) = logical_end.as_mut() {
        *end = end.with_coord(index, -end.coord(index));
    }
    let sibling_primary = primary.flipped();
    let sibling_secondary = secondary.flipped();
    let (sibling_points, sibling_joint_end) = if sibling_primary.is_segment_style() {
        let mut pts = heads;
        if let Some(end) = logical_end {
            pts.push(end);
        }
        (pts, None)
    } else {
        (heads, logical_end)
    };
    // Up: degenerate input falls back to +Z before negation; the
    // mirrored result is normalised (the original's world round-trip
    // preserves length for unit inputs; up is unit by contract).
    let mut up_local = if up.length_squared() < EPSILON_SQ {
        Vec3::Z
    } else {
        up
    };
    up_local = up_local.with_coord(index, -up_local.coord(index));
    let sibling_up = if up_local.length_squared() < EPSILON_SQ {
        Vec3::Z
    } else {
        up_local.normalized()
    };
    MirrorData {
        points: sibling_points,
        up: sibling_up,
        primary: sibling_primary,
        secondary: sibling_secondary,
        joint_end: sibling_joint_end,
    }
}

/// `getBoneByGuideId`: the bone carrying an id iff exactly one does.
pub fn bone_by_guide_id<'a>(bones: &'a [ExistingBone], id: &str) -> Option<&'a ExistingBone> {
    let mut matches = bones.iter().filter(|b| b.guide_id.as_deref() == Some(id));
    let first = matches.next()?;
    if matches.next().is_some() {
        return None;
    }
    Some(first)
}

/// `getSymmetryParentName`: a parent on the mirror plane is shared;
/// else its id-linked sibling; else (X only) the name whose side
/// label swaps to the opposite side, if such a bone exists.
pub fn symmetry_parent_name(
    bones: &[ExistingBone],
    source_parent: &str,
    axis: char,
) -> Option<String> {
    let parent = bones.iter().find(|b| b.name == source_parent)?;
    if bone_on_symmetry_plane(parent, axis) {
        return Some(parent.name.clone());
    }
    if let Some(sibling_id) = &parent.sibling_id
        && let Some(sibling) = bone_by_guide_id(bones, sibling_id)
    {
        return Some(sibling.name.clone());
    }
    if axis != 'X' {
        return None;
    }
    let info = side_label_info(&parent.name)?;
    let sibling_label = if info.side == Side::Left {
        info.right_label.clone()
    } else {
        info.left_label.clone()
    };
    let candidate = side_name(&info.base_name, &sibling_label, info.position);
    if bones.iter().any(|b| b.name == candidate) {
        Some(candidate)
    } else {
        None
    }
}

/// `orderedSelectedBoneChain` over a name list: the names ordered as
/// one parent-child path, or `None` when the set branches, has
/// several roots, is incomplete, or has fewer than two bones.
pub fn ordered_chain(bones: &[ExistingBone], names: &[String]) -> Option<Vec<String>> {
    // The original collects the selection into a set first.
    let mut unique_names: Vec<&String> = Vec::new();
    for name in names {
        if !unique_names.contains(&name) {
            unique_names.push(name);
        }
    }
    let selected: Vec<&ExistingBone> = bones
        .iter()
        .filter(|b| names.iter().any(|n| n == &b.name))
        .collect();
    if selected.len() != unique_names.len() || selected.len() < 2 {
        return None;
    }
    let mut roots: Vec<&ExistingBone> = Vec::new();
    let mut children_of: Vec<(&str, Vec<&ExistingBone>)> = Vec::new();
    for bone in &selected {
        let parent_selected = bone
            .parent
            .as_ref()
            .is_some_and(|p| names.iter().any(|n| n == p));
        if !parent_selected {
            roots.push(bone);
        }
        let children: Vec<&ExistingBone> = selected
            .iter()
            .filter(|child| child.parent.as_deref() == Some(bone.name.as_str()))
            .copied()
            .collect();
        if children.len() > 1 {
            return None;
        }
        children_of.push((bone.name.as_str(), children));
    }
    if roots.len() != 1 {
        return None;
    }
    let mut ordered = Vec::with_capacity(selected.len());
    let mut current = Some(roots[0]);
    while let Some(bone) = current {
        ordered.push(bone.name.clone());
        let children = &children_of
            .iter()
            .find(|(name, _)| *name == bone.name.as_str())
            .expect("every selected bone has a children entry")
            .1;
        current = children.first().copied();
    }
    if ordered.len() != selected.len() {
        return None;
    }
    Some(ordered)
}

/// `symmetrySiblingBoneNames`: resolve a chain's siblings through
/// the persistent ids, with the original's full validation ladder.
pub fn resolve_sibling_names(
    bones: &[ExistingBone],
    source_names: &[String],
) -> Result<Option<Vec<String>>, BuildError> {
    let mut sources: Vec<&ExistingBone> = Vec::with_capacity(source_names.len());
    for name in source_names {
        let bone = bones
            .iter()
            .find(|b| &b.name == name)
            .ok_or_else(|| BuildError::BoneNotFound(name.clone()))?;
        sources.push(bone);
    }
    let linked = sources.iter().filter(|b| b.sibling_id.is_some()).count();
    if linked == 0 {
        return Ok(None);
    }
    if linked != sources.len() {
        return Err(BuildError::IncompleteSiblingIds);
    }
    let mut sibling_names: Vec<String> = Vec::with_capacity(sources.len());
    for source in &sources {
        let source_id = source
            .guide_id
            .as_ref()
            .ok_or(BuildError::MissingSourceId)?;
        let sibling_id = source.sibling_id.as_ref().expect("linked checked");
        let sibling = bone_by_guide_id(bones, sibling_id)
            .filter(|s| s.name != source.name)
            .ok_or(BuildError::SiblingUnresolved)?;
        if sibling_names.iter().any(|n| n == &sibling.name) {
            return Err(BuildError::SiblingDuplicated);
        }
        if sibling.sibling_id.as_ref() != Some(source_id) {
            return Err(BuildError::SiblingPartial);
        }
        sibling_names.push(sibling.name.clone());
    }
    match ordered_chain(bones, &sibling_names) {
        Some(ordered) if ordered == sibling_names => Ok(Some(sibling_names)),
        _ => Err(BuildError::SiblingHierarchy),
    }
}

/// Deterministic id assignment — the port's replacement for the
/// original's random `uuid4().hex`. Ids keep the original's form
/// (32 lowercase hex characters) and are the lowest counter values,
/// rendered in that form, not already used by any bone in the
/// armature (either property). Assignment order is the caller's:
/// per symmetry pair, source id first, then sibling id.
#[derive(Debug, Clone)]
pub struct IdAllocator {
    used: Vec<String>,
    next: u64,
}

impl IdAllocator {
    /// Seed with every id already present in the snapshot.
    pub fn new(bones: &[ExistingBone]) -> IdAllocator {
        let mut used = Vec::new();
        for bone in bones {
            if let Some(id) = &bone.guide_id {
                used.push(id.clone());
            }
            if let Some(id) = &bone.sibling_id {
                used.push(id.clone());
            }
        }
        IdAllocator { used, next: 1 }
    }

    /// The next lowest-collision id.
    pub fn allocate(&mut self) -> String {
        loop {
            let candidate = format!("{:032x}", self.next);
            self.next += 1;
            if !self.used.iter().any(|id| id == &candidate) {
                self.used.push(candidate.clone());
                return candidate;
            }
        }
    }
}

/// `guideControlScale`: average guide element length (elements above
/// EPSILON), falling back to the chain bones' lengths, then to 1.0;
/// scaled by CONTROL_SCALE_RATIO with an absolute floor.
pub fn guide_control_scale(points: &[Vec3], bone_lengths: &[f64]) -> f64 {
    let mut lengths: Vec<f64> = points
        .windows(2)
        .map(|pair| pair[1].sub(pair[0]).length())
        .filter(|length| *length > EPSILON)
        .collect();
    if lengths.is_empty() {
        lengths = bone_lengths
            .iter()
            .copied()
            .filter(|length| *length > EPSILON)
            .collect();
    }
    let average = if lengths.is_empty() {
        1.0
    } else {
        lengths.iter().sum::<f64>() / lengths.len() as f64
    };
    (average * CONTROL_SCALE_RATIO).max(EPSILON * 10.0)
}

/// Whether Add Controls assigns the widget to a bone with this
/// current shape state (`assignBoneGuideControls`): user shapes are
/// preserved; no shape or the tool's own widget is (re)assigned.
pub fn control_assigned(shape: CustomShape) -> bool {
    shape != CustomShape::User
}

/// The result of chain detection over a selection
/// (`getSelectedBoneChainData`, local space).
#[derive(Debug, Clone, PartialEq)]
pub struct Detection {
    pub bone_names: Vec<String>,
    pub primary: Axis,
    pub secondary: Axis,
    pub guide_points: Vec<Vec3>,
    pub up: Vec3,
    pub chain_end: Vec3,
    pub center_index: Option<usize>,
    pub orientation_point: Option<Vec3>,
}

/// `getSelectedBoneChainData` over a snapshot selection.
pub fn detect_chain(bones: &[ExistingBone], selected: &[String]) -> Result<Detection, BuildError> {
    let ordered_names = ordered_chain(bones, selected)
        .ok_or(BuildError::InvalidChain("selection is not one bone chain"))?;
    let ordered: Vec<&ExistingBone> = ordered_names
        .iter()
        .map(|name| {
            bones
                .iter()
                .find(|b| &b.name == name)
                .expect("ordered names come from the snapshot")
        })
        .collect();
    let primary = primary_axis(&ordered);
    let (guide_points, chain_end) = if primary.is_segment_style() {
        let mut points = vec![ordered[0].head];
        points.extend(ordered.iter().map(|b| b.tail));
        let end = *points.last().expect("at least two points");
        (points, end)
    } else {
        let points: Vec<Vec3> = ordered.iter().map(|b| b.head).collect();
        let end = chain_end_point(&ordered, primary);
        (points, end)
    };
    let center_index = closest_halfway_point_index(&guide_points);
    let (secondary, up) = secondary_axis(&ordered, primary, &guide_points);
    let orientation_point = match center_index {
        Some(center) if center > 0 && center < guide_points.len() - 1 => Some(guide_points[center]),
        _ => None,
    };
    Ok(Detection {
        bone_names: ordered_names,
        primary,
        secondary,
        guide_points,
        up,
        chain_end,
        center_index,
        orientation_point,
    })
}
