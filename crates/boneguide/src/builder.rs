//! Chain construction: `generateBoneChain`, `orientExistingBoneChain`
//! and the operator commit sequence, as pure functions over a guide
//! specification and a snapshot of the armature's existing bones.

use crate::rules::{
    BuildError, IdAllocator, apply_side_names, bend_points, bone_basis, control_assigned,
    final_basis, guide_control_scale, guide_on_symmetry_plane, guide_side_labels, mirror_guide,
    normalize_up, resolve_sibling_names, sibling_names_for_source, sibling_names_preserving_side,
    symmetry_parent_name,
};
use crate::spec::{Axis, BoneLayout, ExistingBone, GuideSpec, Mode, RigSpec};
use crate::vec::{CONNECT_RATIO, EPSILON, Vec3, minimum_element_length};

/// One non-degenerate guide element.
#[derive(Debug, Clone, Copy)]
struct Element {
    start: Vec3,
    end: Vec3,
    direction: Vec3,
    length: f64,
}

/// The outcome of one chain generation.
struct ChainOutcome {
    bones: Vec<BoneLayout>,
    skipped: usize,
}

fn layout_from_existing(bone: &ExistingBone) -> BoneLayout {
    BoneLayout {
        name: bone.name.clone(),
        parent: bone.parent.clone(),
        connect: bone.connect,
        head: bone.head,
        tail: bone.tail,
        basis_x: bone.basis_x,
        basis_y: bone.basis_y,
        basis_z: bone.basis_z,
        control: false,
        control_scale: 0.0,
        guide_id: bone.guide_id.clone(),
        sibling_id: bone.sibling_id.clone(),
    }
}

fn find_bone<'a>(bones: &'a [ExistingBone], name: &str) -> Option<&'a ExistingBone> {
    bones.iter().find(|b| b.name == name)
}

/// `generateBoneChain` in local space. `scene` is the snapshot the
/// chain is created into (parent lookup + name occupation);
/// `explicit_names`, when given, must match the created bone count
/// exactly. A parent name that does not resolve creates an
/// unparented chain, exactly as the original's `edit_bones.get`
/// fallback does.
#[allow(clippy::too_many_arguments)]
fn generate_chain(
    scene: &[ExistingBone],
    points: &[Vec3],
    up: Vec3,
    primary: Axis,
    secondary: Axis,
    joint_end: Option<Vec3>,
    parent_name: Option<&str>,
    explicit_names: Option<&[String]>,
) -> Result<ChainOutcome, BuildError> {
    let segment = primary.is_segment_style();
    let mut length_points = points.to_vec();
    if !segment && let Some(end) = joint_end {
        length_points.push(end);
    }
    let min_length = minimum_element_length(&length_points);

    let mut elements: Vec<Element> = Vec::new();
    let mut skipped = 0usize;
    let mut last_skipped = false;
    for pair in points.windows(2) {
        let offset = pair[1].sub(pair[0]);
        let length = offset.length();
        if length <= min_length {
            skipped += 1;
            last_skipped = true;
            continue;
        }
        last_skipped = false;
        elements.push(Element {
            start: pair[0],
            end: pair[1],
            direction: offset.scale(1.0 / length),
            length,
        });
    }

    // The final joint-style bone at the End point copies the incoming
    // element — or the explicit joint endpoint when one is given.
    let mut end_joint: Option<Element> = None;
    if !segment && !points.is_empty() {
        let last = points[points.len() - 1];
        let incoming = if let Some(end) = joint_end {
            Some(end.sub(last))
        } else if points.len() >= 2 && !last_skipped {
            Some(last.sub(points[points.len() - 2]))
        } else {
            None
        };
        if let Some(incoming) = incoming {
            let length = incoming.length();
            if length <= min_length {
                skipped += 1;
            } else {
                end_joint = Some(Element {
                    start: last,
                    end: last.add(incoming),
                    direction: incoming.scale(1.0 / length),
                    length,
                });
            }
        }
    }

    if elements.is_empty() && end_joint.is_none() {
        return Ok(ChainOutcome {
            bones: Vec::new(),
            skipped,
        });
    }

    let mut bone_data = elements;
    if let Some(joint) = end_joint {
        bone_data.push(joint);
    }
    if let Some(names) = explicit_names
        && names.len() != bone_data.len()
    {
        return Err(BuildError::NameCountMismatch);
    }

    let up_local = normalize_up(up);
    let existing_parent = parent_name.and_then(|name| find_bone(scene, name));
    let mut occupied: Vec<String> = scene.iter().map(|b| b.name.clone()).collect();
    let mut bones: Vec<BoneLayout> = Vec::with_capacity(bone_data.len());
    for (index, element) in bone_data.iter().enumerate() {
        let candidate = match explicit_names {
            Some(names) => names[index].clone(),
            None => "Bone".to_string(),
        };
        let name = crate::rules::blender_uniquify(&occupied, &candidate);
        occupied.push(name.clone());

        let basis = bone_basis(primary, secondary, element.direction, up_local)?;
        let mut head = element.start;
        // Segment tails are the next guide point; joint-style tails
        // extend from the head along the basis Y row (the original
        // always extends along basis["Y"]) by the element length.
        let tail = if segment {
            element.end
        } else {
            let local_length = element.end.sub(element.start).length().max(EPSILON);
            element.start.add(basis[1].scale(local_length))
        };

        let (parent, connect) = if index > 0 {
            let previous = &bones[index - 1];
            if segment {
                head = previous.tail;
            }
            (Some(previous.name.clone()), segment)
        } else if let Some(parent_bone) = existing_parent {
            let bone_length = tail.sub(head).length();
            let reference = parent_bone.length().max(bone_length);
            let tolerance = (reference * CONNECT_RATIO).max(EPSILON);
            if segment && head.sub(parent_bone.tail).length() <= tolerance {
                head = parent_bone.tail;
                (Some(parent_bone.name.clone()), true)
            } else {
                (Some(parent_bone.name.clone()), false)
            }
        } else {
            (None, false)
        };

        let (basis_x, basis_y, basis_z) = final_basis(basis[2], head, tail);
        bones.push(BoneLayout {
            name,
            parent,
            connect,
            head,
            tail,
            basis_x,
            basis_y,
            basis_z,
            control: false,
            control_scale: 0.0,
            guide_id: None,
            sibling_id: None,
        });
    }
    Ok(ChainOutcome { bones, skipped })
}

/// The outcome of one re-orientation.
struct OrientOutcome {
    bones: Vec<BoneLayout>,
    zero_length: bool,
}

/// `orientExistingBoneChain` in local space. A single element at or
/// below the minimum length blocks the whole update atomically
/// (`zero_length`), where create mode would have skipped it.
#[allow(clippy::too_many_arguments)]
fn orient_chain(
    scene: &[ExistingBone],
    target_names: &[String],
    points: &[Vec3],
    up: Vec3,
    primary: Axis,
    secondary: Axis,
    joint_end: Option<Vec3>,
) -> Result<OrientOutcome, BuildError> {
    let segment = primary.is_segment_style();
    let mut targets: Vec<&ExistingBone> = Vec::with_capacity(target_names.len());
    for name in target_names {
        targets.push(find_bone(scene, name).ok_or_else(|| BuildError::BoneNotFound(name.clone()))?);
    }
    if segment {
        if points.len() != targets.len() + 1 {
            return Err(BuildError::InvalidSegmentPointCount);
        }
    } else if points.len() != targets.len() {
        return Err(BuildError::InvalidJointPointCount);
    }

    let unchanged = |targets: &[&ExistingBone]| OrientOutcome {
        bones: targets.iter().map(|b| layout_from_existing(b)).collect(),
        zero_length: true,
    };

    let mut length_points = points.to_vec();
    if !segment && let Some(end) = joint_end {
        length_points.push(end);
    }
    let min_length = minimum_element_length(&length_points);

    let mut elements: Vec<Element> = Vec::new();
    for pair in points.windows(2) {
        let offset = pair[1].sub(pair[0]);
        let length = offset.length();
        if length <= min_length {
            return Ok(unchanged(&targets));
        }
        elements.push(Element {
            start: pair[0],
            end: pair[1],
            direction: offset.scale(1.0 / length),
            length,
        });
    }
    let mut joint_end_data: Option<Element> = None;
    if !segment
        && let Some(end) = joint_end
        && !points.is_empty()
    {
        let start = points[points.len() - 1];
        let offset = end.sub(start);
        let length = offset.length();
        if length <= min_length {
            return Ok(unchanged(&targets));
        }
        joint_end_data = Some(Element {
            start,
            end,
            direction: offset.scale(1.0 / length),
            length,
        });
    }
    if elements.is_empty() && joint_end_data.is_none() {
        return Ok(unchanged(&targets));
    }

    let up_local = normalize_up(up);
    let mut bones: Vec<BoneLayout> = Vec::with_capacity(targets.len());
    for (index, target) in targets.iter().enumerate() {
        let mut layout = layout_from_existing(target);
        layout.connect = false;
        if segment {
            layout.head = points[index];
            layout.tail = points[index + 1];
            let basis = bone_basis(primary, secondary, elements[index].direction, up_local)?;
            let (x, y, z) = final_basis(basis[2], layout.head, layout.tail);
            layout.basis_x = x;
            layout.basis_y = y;
            layout.basis_z = z;
        } else {
            let (direction, end_world) = if index < elements.len() {
                (elements[index].direction, points[index + 1])
            } else if let Some(joint) = &joint_end_data {
                (
                    joint.direction,
                    joint_end.expect("joint end data implies an endpoint"),
                )
            } else {
                let last = elements[elements.len() - 1];
                (
                    last.direction,
                    points[index].add(last.direction.scale(last.length)),
                )
            };
            let basis = bone_basis(primary, secondary, direction, up_local)?;
            let head = points[index];
            let local_length = end_world.sub(head).length().max(EPSILON);
            let tail = head.add(basis[1].scale(local_length));
            layout.head = head;
            layout.tail = tail;
            let (x, y, z) = final_basis(basis[2], head, tail);
            layout.basis_x = x;
            layout.basis_y = y;
            layout.basis_z = z;
        }
        bones.push(layout);
    }

    if segment {
        // Reconnect the chain, then keep a pre-existing connection of
        // the first bone to an outside parent when the first guide
        // point still lies on that parent's tail.
        for index in 1..bones.len() {
            if bones[index].parent.as_deref() == Some(targets[index - 1].name.as_str()) {
                bones[index].head = bones[index - 1].tail;
                bones[index].connect = true;
            }
        }
        let first_parent = targets[0].parent.clone();
        if let Some(parent_name) = first_parent
            && targets[0].connect
        {
            // The parent's current tail/length: a target parent
            // would use its new layout; an outside parent its
            // snapshot values.
            let (parent_tail, parent_length) =
                if let Some(parent_layout) = bones.iter().find(|b| b.name == parent_name) {
                    (
                        parent_layout.tail,
                        parent_layout.tail.sub(parent_layout.head).length(),
                    )
                } else if let Some(parent_bone) = find_bone(scene, &parent_name) {
                    (parent_bone.tail, parent_bone.length())
                } else {
                    (Vec3::ZERO, 0.0)
                };
            let first_length = bones[0].tail.sub(bones[0].head).length();
            let tolerance = (first_length.max(parent_length) * CONNECT_RATIO).max(EPSILON);
            if bones[0].head.sub(parent_tail).length() <= tolerance {
                bones[0].head = parent_tail;
                bones[0].connect = true;
            }
        }
        // Head snaps after orientation move the basis with the bone;
        // recompute so the layout describes the final geometry (the
        // snap distance is bounded by the connect tolerance).
        for bone in bones.iter_mut() {
            let desired_z = bone.basis_z;
            let (x, y, z) = final_basis(desired_z, bone.head, bone.tail);
            bone.basis_x = x;
            bone.basis_y = y;
            bone.basis_z = z;
        }
    }
    Ok(OrientOutcome {
        bones,
        zero_length: false,
    })
}

/// Assign cross-referencing ids to a source/sibling pair of chains
/// (`linkSymmetryBones`, with the deterministic allocator).
fn link_symmetry(
    allocator: &mut IdAllocator,
    source: &mut [BoneLayout],
    sibling: &mut [BoneLayout],
) -> Result<(), BuildError> {
    if source.len() != sibling.len() {
        return Err(BuildError::SymmetryCountMismatch);
    }
    for (src, sib) in source.iter_mut().zip(sibling.iter_mut()) {
        let source_id = allocator.allocate();
        let sibling_id = allocator.allocate();
        src.guide_id = Some(source_id.clone());
        src.sibling_id = Some(sibling_id.clone());
        sib.guide_id = Some(sibling_id);
        sib.sibling_id = Some(source_id);
    }
    Ok(())
}

/// Apply the Add Controls rule to a set of layouts: bones whose
/// current shape state allows it receive the widget at the chain
/// scale. Returns whether any bone was assigned.
fn apply_controls(
    layouts: &mut [BoneLayout],
    shapes: &[crate::spec::CustomShape],
    scale: f64,
) -> bool {
    let mut any = false;
    for (layout, shape) in layouts.iter_mut().zip(shapes.iter()) {
        if control_assigned(*shape) {
            layout.control = true;
            layout.control_scale = scale;
            any = true;
        }
    }
    any
}

/// Convert a created layout back into a snapshot bone for follow-up
/// resolution steps (sibling parenting reads the live armature).
fn layout_as_existing(layout: &BoneLayout) -> ExistingBone {
    ExistingBone {
        name: layout.name.clone(),
        parent: layout.parent.clone(),
        connect: layout.connect,
        head: layout.head,
        tail: layout.tail,
        basis_x: layout.basis_x,
        basis_y: layout.basis_y,
        basis_z: layout.basis_z,
        guide_id: layout.guide_id.clone(),
        sibling_id: layout.sibling_id.clone(),
        custom_shape: crate::spec::CustomShape::None,
    }
}

/// Build the rig specification for one guide. Mirrors the operator's
/// `commit` sequence: symmetry data is prepared first; the source
/// chain is generated; X symmetry renames it and derives sibling
/// names, Y/Z symmetry preserves labels; the sibling chain is
/// generated with the mirrored guide; ids are linked; controls are
/// assigned last.
pub fn build(guide: &GuideSpec) -> Result<RigSpec, BuildError> {
    if guide.mode == Mode::Detect {
        return Err(BuildError::WrongMode);
    }
    let effective = bend_points(&guide.points, guide.bend);
    let symmetry = guide.symmetry;

    if let Some(axis) = symmetry
        && guide_on_symmetry_plane(&effective, axis)
    {
        return Err(BuildError::GuideOnSymmetryPlane);
    }
    let mirror = symmetry
        .map(|axis| mirror_guide(&effective, guide.up, guide.primary, guide.secondary, axis));

    match guide.mode {
        Mode::Create => build_create(guide, &effective, mirror.as_ref()),
        Mode::Orient => build_orient(guide, &effective, mirror.as_ref()),
        Mode::Detect => unreachable!("detect refused above"),
    }
}

fn build_create(
    guide: &GuideSpec,
    effective: &[Vec3],
    mirror: Option<&crate::rules::MirrorData>,
) -> Result<RigSpec, BuildError> {
    let scene = &guide.existing;
    let mut source = generate_chain(
        scene,
        effective,
        guide.up,
        guide.primary,
        guide.secondary,
        guide.joint_end,
        guide.parent.as_deref(),
        None,
    )?;
    let skipped = source.skipped;
    let mut all_bones: Vec<BoneLayout> = Vec::new();
    let mut widget = false;

    if let (Some(axis), Some(mirror)) = (guide.symmetry, mirror) {
        // Name space: snapshot + created source bones.
        let mut names: Vec<String> = scene.iter().map(|b| b.name.clone()).collect();
        names.extend(source.bones.iter().map(|b| b.name.clone()));
        let source_names: Vec<String> = source.bones.iter().map(|b| b.name.clone()).collect();

        let sibling_names = if axis == 'X' {
            let (source_label, sibling_label) = guide_side_labels(effective, guide.side_preset);
            let renamed = apply_side_names(&mut names, &source_names, &source_label)?;
            // Renaming moves names; parent references within the
            // chain follow their bone.
            rename_layouts(&mut source.bones, &source_names, &renamed);
            sibling_names_for_source(&names, &renamed, &sibling_label)?
        } else {
            sibling_names_preserving_side(&names, &source_names)
        };

        // The sibling's parent resolves against the live armature:
        // snapshot bones plus the just-created source chain.
        let mut live: Vec<ExistingBone> = scene.clone();
        live.extend(source.bones.iter().map(layout_as_existing));
        let sibling_parent = match &guide.parent {
            Some(parent) => Some(
                symmetry_parent_name(&live, parent, axis)
                    .ok_or(BuildError::SymmetryParentUnresolved)?,
            ),
            None => None,
        };

        let mut sibling = generate_chain(
            &live,
            &mirror.points,
            mirror.up,
            mirror.primary,
            mirror.secondary,
            mirror.joint_end,
            sibling_parent.as_deref(),
            Some(&sibling_names),
        )?;
        if sibling.bones.len() != source.bones.len() {
            return Err(BuildError::SymmetryCountMismatch);
        }
        let mut allocator = IdAllocator::new(scene);
        link_symmetry(&mut allocator, &mut source.bones, &mut sibling.bones)?;

        if guide.add_controls {
            let lengths: Vec<f64> = source
                .bones
                .iter()
                .map(|b| b.tail.sub(b.head).length())
                .collect();
            let scale = guide_control_scale(effective, &lengths);
            let shapes = vec![crate::spec::CustomShape::None; source.bones.len()];
            widget |= apply_controls(&mut source.bones, &shapes, scale);
            let shapes = vec![crate::spec::CustomShape::None; sibling.bones.len()];
            widget |= apply_controls(&mut sibling.bones, &shapes, scale);
        }
        all_bones.extend(source.bones);
        all_bones.extend(sibling.bones);
    } else {
        if guide.add_controls {
            let lengths: Vec<f64> = source
                .bones
                .iter()
                .map(|b| b.tail.sub(b.head).length())
                .collect();
            let scale = guide_control_scale(effective, &lengths);
            let shapes = vec![crate::spec::CustomShape::None; source.bones.len()];
            widget = apply_controls(&mut source.bones, &shapes, scale);
        }
        all_bones.extend(source.bones);
    }

    Ok(RigSpec {
        armature_name: guide.armature_name.clone(),
        skipped,
        zero_length: false,
        widget,
        bones: all_bones,
    })
}

/// Rename layouts after `apply_side_names`: names and the parent
/// references pointing at them.
fn rename_layouts(layouts: &mut [BoneLayout], old_names: &[String], new_names: &[String]) {
    for layout in layouts.iter_mut() {
        if let Some(parent) = &layout.parent
            && let Some(pos) = old_names.iter().position(|n| n == parent)
        {
            layout.parent = Some(new_names[pos].clone());
        }
        if let Some(pos) = old_names.iter().position(|n| n == &layout.name) {
            layout.name = new_names[pos].clone();
        }
    }
}

fn build_orient(
    guide: &GuideSpec,
    effective: &[Vec3],
    mirror: Option<&crate::rules::MirrorData>,
) -> Result<RigSpec, BuildError> {
    let scene = &guide.existing;
    if guide.targets.is_empty() {
        return Err(BuildError::NoTargets);
    }
    let mut source = orient_chain(
        scene,
        &guide.targets,
        effective,
        guide.up,
        guide.primary,
        guide.secondary,
        guide.joint_end,
    )?;
    if source.zero_length {
        return Ok(RigSpec {
            armature_name: guide.armature_name.clone(),
            skipped: 0,
            zero_length: true,
            widget: false,
            bones: source.bones,
        });
    }

    let mut widget = false;
    let mut all_bones: Vec<BoneLayout> = Vec::new();
    if let (Some(axis), Some(mirror)) = (guide.symmetry, mirror) {
        match resolve_sibling_names(scene, &guide.targets)? {
            Some(sibling_names) => {
                // Linked sibling: re-orient it with the mirrored
                // guide; no renaming, no relinking.
                let sibling = orient_chain(
                    scene,
                    &sibling_names,
                    &mirror.points,
                    mirror.up,
                    mirror.primary,
                    mirror.secondary,
                    mirror.joint_end,
                )?;
                if guide.add_controls {
                    widget |= apply_controls_for_targets(
                        guide,
                        &mut source.bones,
                        &guide.targets,
                        effective,
                    );
                    let mut sibling_bones = sibling.bones;
                    widget |= apply_controls_for_targets(
                        guide,
                        &mut sibling_bones,
                        &sibling_names,
                        effective,
                    );
                    all_bones.extend(source.bones);
                    all_bones.extend(sibling_bones);
                } else {
                    all_bones.extend(source.bones);
                    all_bones.extend(sibling.bones);
                }
            }
            None => {
                // Unlinked: generate the sibling chain and link it,
                // as in create mode. Sibling names derive from the
                // target names; the sibling parent from the first
                // target's parent.
                let names: Vec<String> = scene.iter().map(|b| b.name.clone()).collect();
                let sibling_names = if axis == 'X' {
                    let (source_label, sibling_label) =
                        guide_side_labels(effective, guide.side_preset);
                    let _ = source_label;
                    sibling_names_for_source(&names, &guide.targets, &sibling_label)?
                } else {
                    sibling_names_preserving_side(&names, &guide.targets)
                };
                let source_parent = guide
                    .targets
                    .first()
                    .and_then(|first| find_bone(scene, first))
                    .and_then(|bone| bone.parent.clone());
                let sibling_parent = match &source_parent {
                    Some(parent) => Some(
                        symmetry_parent_name(scene, parent, axis)
                            .ok_or(BuildError::SymmetryParentUnresolved)?,
                    ),
                    None => None,
                };
                let mut sibling = generate_chain(
                    scene,
                    &mirror.points,
                    mirror.up,
                    mirror.primary,
                    mirror.secondary,
                    mirror.joint_end,
                    sibling_parent.as_deref(),
                    Some(&sibling_names),
                )?;
                if sibling.bones.len() != source.bones.len() {
                    return Err(BuildError::SymmetryCountMismatch);
                }
                // Linking writes fresh ids onto the existing source
                // bones as well as the generated sibling.
                let mut allocator = IdAllocator::new(scene);
                link_symmetry(&mut allocator, &mut source.bones, &mut sibling.bones)?;
                if guide.add_controls {
                    widget |= apply_controls_for_targets(
                        guide,
                        &mut source.bones,
                        &guide.targets,
                        effective,
                    );
                    let shapes = vec![crate::spec::CustomShape::None; sibling.bones.len()];
                    let lengths: Vec<f64> = sibling
                        .bones
                        .iter()
                        .map(|b| b.tail.sub(b.head).length())
                        .collect();
                    let scale = guide_control_scale(effective, &lengths);
                    let mut sibling_bones = sibling.bones;
                    widget |= apply_controls(&mut sibling_bones, &shapes, scale);
                    all_bones.extend(source.bones);
                    all_bones.extend(sibling_bones);
                } else {
                    all_bones.extend(source.bones);
                    all_bones.extend(sibling.bones);
                }
            }
        }
    } else {
        if guide.add_controls {
            widget =
                apply_controls_for_targets(guide, &mut source.bones, &guide.targets, effective);
        }
        all_bones.extend(source.bones);
    }

    Ok(RigSpec {
        armature_name: guide.armature_name.clone(),
        skipped: 0,
        zero_length: false,
        widget,
        bones: all_bones,
    })
}

/// Add Controls for orient targets: the snapshot decides which bones
/// keep a user shape; the scale comes from the guide.
fn apply_controls_for_targets(
    guide: &GuideSpec,
    layouts: &mut [BoneLayout],
    target_names: &[String],
    effective: &[Vec3],
) -> bool {
    let shapes: Vec<crate::spec::CustomShape> = target_names
        .iter()
        .map(|name| {
            find_bone(&guide.existing, name)
                .map(|b| b.custom_shape)
                .unwrap_or(crate::spec::CustomShape::None)
        })
        .collect();
    let lengths: Vec<f64> = layouts
        .iter()
        .map(|b| b.tail.sub(b.head).length())
        .collect();
    let scale = guide_control_scale(effective, &lengths);
    apply_controls(layouts, &shapes, scale)
}
