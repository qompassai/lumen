//! Adversarial half of the estate test split: malformed specs, id
//! collisions, degenerate geometry, mirror-of-mirrored chains, and
//! the original's own error ladder, rung by rung.

use boneguide::rules::{BuildError, IdAllocator, bone_basis, mirror_guide};
use boneguide::spec::{Axis, CustomShape, ExistingBone};
use boneguide::vec::Vec3;
use boneguide::{build, parse_guide};

fn guide(body: &str) -> String {
    format!("boneguide-guide/1\n{body}")
}

fn create_guide(extra_bones: &str) -> String {
    guide(&format!(
        "armature=Armature\nmode=create\nprimary=+Y\nsecondary=+Z\nbend=1.000000\n\
         up=(0.000000,0.000000,1.000000)\njoint_end=none\nparent=none\nsymmetry=none\n\
         side_preset=SUFFIX_DOT_L_R\nadd_controls=false\npoints=3\n\
         p=(0.000000,0.000000,0.000000)\np=(0.000000,1.000000,0.000000)\n\
         p=(0.000000,2.000000,0.000000)\norientation=none\n{extra_bones}"
    ))
}

fn bone_line(
    name: &str,
    parent: &str,
    head: &str,
    tail: &str,
    guide_id: &str,
    sibling_id: &str,
) -> String {
    format!(
        "bone={name} parent={parent} connect=false head={head} tail={tail} \
         basis_x=(1.000000,0.000000,0.000000) basis_y=(0.000000,1.000000,0.000000) \
         basis_z=(0.000000,0.000000,1.000000) guide_id={guide_id} \
         sibling_id={sibling_id} custom_shape=none\n"
    )
}

// ----------------------------------------------------------------------
// Malformed specs
// ----------------------------------------------------------------------

#[test]
fn bad_header_refused() {
    let err = parse_guide("boneguide-guide/2\nmode=create\npoints=0\n").unwrap_err();
    assert!(err.to_string().contains("bad header"), "{err}");
}

#[test]
fn nan_coordinate_refused() {
    let text = create_guide("").replace(
        "p=(0.000000,1.000000,0.000000)",
        "p=(0.000000,nan,0.000000)",
    );
    let err = parse_guide(&text).unwrap_err();
    assert!(err.to_string().contains("not a number"), "{err}");
}

#[test]
fn point_count_mismatch_refused() {
    let text = create_guide("").replace("points=3", "points=2");
    let err = parse_guide(&text).unwrap_err();
    assert!(err.to_string().contains("point count mismatch"), "{err}");
}

#[test]
fn duplicate_field_refused() {
    let text = create_guide("").replace("bend=1.000000", "bend=1.000000\nbend=0.500000");
    assert!(parse_guide(&text).is_err());
}

#[test]
fn unknown_preset_refused() {
    let text = create_guide("").replace("SUFFIX_DOT_L_R", "SIDEWAYS_Q");
    let err = parse_guide(&text).unwrap_err();
    assert!(
        err.to_string().contains("Invalid side identifier preset"),
        "{err}"
    );
}

#[test]
fn oversized_line_refused() {
    let mut text = create_guide("");
    text.push_str(&"x".repeat(5000));
    assert!(parse_guide(&text).is_err());
}

// ----------------------------------------------------------------------
// Rule-level refusals and clamps
// ----------------------------------------------------------------------

#[test]
fn same_primary_secondary_refused() {
    let err = bone_basis(
        Axis::parse("+Y").unwrap(),
        Axis::parse("-Y").unwrap(),
        Vec3::Y,
        Vec3::Z,
    )
    .unwrap_err();
    assert_eq!(err, BuildError::SameAxes);
    assert_eq!(
        err.to_string(),
        "Primary and secondary axes must be different"
    );
}

#[test]
fn bend_clamps_like_the_original() {
    // setBend clamps to [0, 1]: an out-of-range bend builds exactly
    // like bend=1.
    let clamped = create_guide("").replace("bend=1.000000", "bend=7.500000");
    let normal = create_guide("");
    let a = build(&parse_guide(&clamped).unwrap()).unwrap().to_text();
    let b = build(&parse_guide(&normal).unwrap()).unwrap().to_text();
    assert_eq!(a, b);
}

#[test]
fn guide_on_symmetry_plane_refused() {
    let text = guide(
        "armature=Armature\nmode=create\nprimary=+Y\nsecondary=+Z\nbend=1.000000\n\
         up=(0.000000,0.000000,1.000000)\njoint_end=none\nparent=none\nsymmetry=X\n\
         side_preset=SUFFIX_DOT_L_R\nadd_controls=false\npoints=3\n\
         p=(0.000000,0.000000,0.000000)\np=(0.000000,1.000000,0.000000)\n\
         p=(0.000000,2.000000,0.000000)\norientation=none\n",
    );
    let err = build(&parse_guide(&text).unwrap()).unwrap_err();
    assert_eq!(err, BuildError::GuideOnSymmetryPlane);
}

#[test]
fn orient_point_count_errors_mirror_the_original() {
    let bones = format!(
        "{}{}",
        bone_line("A", "none", "(0,0,0)", "(0,1,0)", "none", "none"),
        bone_line("B", "A", "(0,1,0)", "(0,2,0)", "none", "none"),
    );
    let text = guide(&format!(
        "armature=Armature\nmode=orient\nprimary=+Y\nsecondary=+Z\nbend=1.000000\n\
         up=(0.000000,0.000000,1.000000)\njoint_end=none\nparent=none\nsymmetry=none\n\
         side_preset=SUFFIX_DOT_L_R\nadd_controls=false\npoints=2\n\
         p=(0.000000,0.000000,0.000000)\np=(0.000000,1.000000,0.000000)\n\
         orientation=none\ntarget=A\ntarget=B\n{bones}"
    ));
    let err = build(&parse_guide(&text).unwrap()).unwrap_err();
    assert_eq!(err, BuildError::InvalidSegmentPointCount);
    assert_eq!(err.to_string(), "Invalid +Y guide point count");
}

#[test]
fn orient_missing_target_bone_named() {
    let text = guide(
        "armature=Armature\nmode=orient\nprimary=+Y\nsecondary=+Z\nbend=1.000000\n\
         up=(0.000000,0.000000,1.000000)\njoint_end=none\nparent=none\nsymmetry=none\n\
         side_preset=SUFFIX_DOT_L_R\nadd_controls=false\npoints=3\n\
         p=(0.000000,0.000000,0.000000)\np=(0.000000,1.000000,0.000000)\n\
         p=(0.000000,2.000000,0.000000)\norientation=none\ntarget=Ghost\ntarget=AlsoGhost\n",
    );
    let err = build(&parse_guide(&text).unwrap()).unwrap_err();
    assert_eq!(err, BuildError::BoneNotFound("Ghost".to_string()));
}

// ----------------------------------------------------------------------
// Id collisions
// ----------------------------------------------------------------------

fn existing_with_ids() -> Vec<ExistingBone> {
    vec![ExistingBone {
        name: "Taken".to_string(),
        parent: None,
        connect: false,
        head: Vec3::ZERO,
        tail: Vec3::Y,
        basis_x: Vec3::X,
        basis_y: Vec3::Y,
        basis_z: Vec3::Z,
        guide_id: Some("00000000000000000000000000000001".to_string()),
        sibling_id: Some("00000000000000000000000000000002".to_string()),
        custom_shape: CustomShape::None,
    }]
}

#[test]
fn allocator_skips_colliding_ids() {
    let mut alloc = IdAllocator::new(&existing_with_ids());
    // 1 and 2 are taken by the snapshot; the allocator must skip both.
    assert_eq!(alloc.allocate(), "00000000000000000000000000000003");
    assert_eq!(alloc.allocate(), "00000000000000000000000000000004");
}

#[test]
fn allocator_ids_keep_the_original_form() {
    let mut alloc = IdAllocator::new(&[]);
    let id = alloc.allocate();
    assert_eq!(id.len(), 32);
    assert!(
        id.chars()
            .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
    );
}

// ----------------------------------------------------------------------
// Mirror of mirrored chains
// ----------------------------------------------------------------------

#[test]
fn mirror_of_mirror_restores_the_guide() {
    // A straight-tailed segment guide is an exact involution.
    let points = vec![
        Vec3::new(0.5, 0.0, 0.0),
        Vec3::new(0.8, 1.0, 0.0),
        Vec3::new(0.8, 2.0, 0.0),
        Vec3::new(0.8, 3.0, 0.0),
    ];
    let once = mirror_guide(
        &points,
        Vec3::Z,
        Axis::parse("+Y").unwrap(),
        Axis::parse("+Z").unwrap(),
        'X',
    );
    let twice = mirror_guide(&once.points, once.up, once.primary, once.secondary, 'X');
    assert_eq!(twice.points, points);
    assert_eq!(twice.primary, Axis::parse("+Y").unwrap());
    assert_eq!(twice.secondary, Axis::parse("+Z").unwrap());
    assert_eq!(twice.joint_end, None);
    assert!((twice.up.z - 1.0).abs() < 1e-12);
}

#[test]
fn mirror_of_segment_guide_loses_the_end_point_by_design() {
    // The original's mirror converts a +Y guide into a joint-style
    // sibling: the End point survives exactly as the sibling's joint
    // endpoint, but the guide-level transform is not an involution —
    // re-mirroring reconstructs the end by extrapolating the last
    // element instead of restoring the original End.
    let points = vec![
        Vec3::new(0.5, 0.0, 0.0),
        Vec3::new(0.8, 1.0, 0.0),
        Vec3::new(0.8, 2.0, 0.0),
        Vec3::new(0.5, 3.0, 0.0),
    ];
    let once = mirror_guide(
        &points,
        Vec3::Z,
        Axis::parse("+Y").unwrap(),
        Axis::parse("+Z").unwrap(),
        'X',
    );
    assert_eq!(once.points.len(), 3);
    assert_eq!(
        once.joint_end,
        Some(Vec3::new(-0.5, 3.0, 0.0)),
        "the End point survives as the joint endpoint"
    );
    let twice = mirror_guide(&once.points, once.up, once.primary, once.secondary, 'X');
    assert_eq!(twice.points[..3], points[..3]);
    assert_eq!(
        twice.points[3],
        Vec3::new(0.8, 3.0, 0.0),
        "the end is the extrapolation of the last element, not the original End"
    );
}

#[test]
fn mirror_of_mirror_restores_a_joint_guide() {
    let points = vec![
        Vec3::new(0.5, 0.0, 0.0),
        Vec3::new(1.5, 0.2, 0.0),
        Vec3::new(2.5, 0.2, 0.4),
    ];
    let once = mirror_guide(
        &points,
        Vec3::Z,
        Axis::parse("+X").unwrap(),
        Axis::parse("+Z").unwrap(),
        'X',
    );
    // Joint style: the sibling's endpoint is the mirrored logical end.
    assert!(once.joint_end.is_some());
    let twice = mirror_guide(&once.points, once.up, once.primary, once.secondary, 'X');
    assert_eq!(twice.points, points);
    assert_eq!(twice.primary, Axis::parse("+X").unwrap());
}

// ----------------------------------------------------------------------
// Degenerate geometry
// ----------------------------------------------------------------------

#[test]
fn degenerate_snapshot_bone_detects_without_panic() {
    // A zero-length bone in the selection: detection must fall back
    // to the unit axes exactly like boneLocalAxis does.
    let text = guide(&format!(
        "armature=Armature\nmode=detect\npoints=0\norientation=none\n\
         target=A\ntarget=B\n{}{}",
        bone_line("A", "none", "(0,0,0)", "(0,0,0)", "none", "none"),
        bone_line("B", "A", "(0,0,0)", "(0,1,0)", "none", "none"),
    ));
    let parsed = parse_guide(&text).unwrap();
    let detection = boneguide::detect_chain(&parsed.existing, &parsed.targets).unwrap();
    assert_eq!(detection.primary, Axis::parse("+Y").unwrap());
}

#[test]
fn branched_selection_is_invalid() {
    let text = guide(&format!(
        "armature=Armature\nmode=detect\npoints=0\norientation=none\n\
         target=A\ntarget=B\ntarget=C\n{}{}{}",
        bone_line("A", "none", "(0,0,0)", "(0,1,0)", "none", "none"),
        bone_line("B", "A", "(0,1,0)", "(0,2,0)", "none", "none"),
        bone_line("C", "A", "(0,1,0)", "(1,2,0)", "none", "none"),
    ));
    let parsed = parse_guide(&text).unwrap();
    let err = boneguide::detect_chain(&parsed.existing, &parsed.targets).unwrap_err();
    assert_eq!(
        err,
        BuildError::InvalidChain("selection is not one bone chain")
    );
}

#[test]
fn all_degenerate_guide_creates_nothing() {
    // The original returns created=0 for an all-zero guide instead of
    // raising, even before any armature check.
    let text = guide(
        "armature=Armature\nmode=create\nprimary=+Y\nsecondary=+Z\nbend=1.000000\n\
         up=(0.000000,0.000000,1.000000)\njoint_end=none\nparent=none\nsymmetry=none\n\
         side_preset=SUFFIX_DOT_L_R\nadd_controls=false\npoints=3\n\
         p=(1.000000,1.000000,1.000000)\np=(1.000000,1.000000,1.000000)\n\
         p=(1.000000,1.000000,1.000000)\norientation=none\n",
    );
    let rig = build(&parse_guide(&text).unwrap()).unwrap();
    assert!(rig.bones.is_empty());
    assert_eq!(rig.skipped, 2);
}
