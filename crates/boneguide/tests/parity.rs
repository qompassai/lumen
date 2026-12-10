//! Parity: the port's outputs against the original add-on's
//! measured behaviour, field by field.
//!
//! The fixtures were transcribed from the study drivers' dumps
//! (fixtures/transcribe.py) of the original's own apply paths
//! running headless on the estate full build (Blender 5.3.0).
//! Names, parents, connection flags, control flags and counts
//! compare exactly. Floats compare within 2e-6 — the original's
//! mathutils vectors are float32 (unit roundoff 6e-8) and its
//! basis chain accumulates a dozen roundings, putting its own
//! noise floor at ~1e-6 (the largest deviation observed anywhere
//! in the fixture set is 1.04e-6, on a mirrored chain's basis
//! component; every other field is at or below 7.9e-7). The port
//! computes in float64. Ids compare by cross-reference structure (tokenised
//! by first appearance): the original's are random uuids, the
//! port's are the deterministic lowest-collision assignments.

use boneguide::spec::fmt_vec3;
use boneguide::vec::Vec3;
use boneguide::{build, detect_chain, parse_guide, parse_rig};
use std::path::PathBuf;

const TOL: f64 = 2e-6;

fn fixture(name: &str) -> String {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("fixtures")
        .join(name);
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"))
}

fn close(a: f64, b: f64, what: &str, case: &str, max_dev: &mut f64) {
    let dev = (a - b).abs();
    if dev > *max_dev {
        *max_dev = dev;
    }
    assert!(
        dev <= TOL,
        "{case}: {what}: port {a} vs measured {b} (deviation {dev})"
    );
}

fn close_vec(a: Vec3, b: Vec3, what: &str, case: &str, max_dev: &mut f64) {
    close(a.x, b.x, &format!("{what}.x"), case, max_dev);
    close(a.y, b.y, &format!("{what}.y"), case, max_dev);
    close(a.z, b.z, &format!("{what}.z"), case, max_dev);
}

/// Replace each distinct id with a token by first appearance, so
/// the cross-reference structure compares exactly.
fn tokenise(ids: &[Option<String>]) -> Vec<Option<String>> {
    let mut tokens: Vec<String> = Vec::new();
    ids.iter()
        .map(|id| {
            id.as_ref().map(|value| {
                if let Some(pos) = tokens.iter().position(|t| t == value) {
                    format!("ID{pos}")
                } else {
                    tokens.push(value.clone());
                    format!("ID{}", tokens.len() - 1)
                }
            })
        })
        .collect()
}

fn build_case(case: &str) {
    let guide = parse_guide(&fixture(&format!("{case}.guide"))).expect("guide parses");
    let rig = build(&guide).unwrap_or_else(|e| panic!("{case}: build refused: {e}"));
    let expected = parse_rig(&fixture(&format!("{case}.expected"))).expect("expected parses");
    let mut max_dev = 0.0f64;
    assert_eq!(
        rig.armature_name, expected.armature_name,
        "{case}: armature"
    );
    assert_eq!(rig.skipped, expected.skipped, "{case}: skipped");
    assert_eq!(rig.zero_length, expected.zero_length, "{case}: zero_length");
    assert_eq!(rig.widget, expected.widget, "{case}: widget");
    assert_eq!(
        rig.bones.len(),
        expected.bones.len(),
        "{case}: bone count (port {:?} vs measured {:?})",
        rig.bones.iter().map(|b| &b.name).collect::<Vec<_>>(),
        expected.bones.iter().map(|b| &b.name).collect::<Vec<_>>()
    );
    let port_ids: Vec<Option<String>> = rig
        .bones
        .iter()
        .flat_map(|b| [b.guide_id.clone(), b.sibling_id.clone()])
        .collect();
    let expected_ids: Vec<Option<String>> = expected
        .bones
        .iter()
        .flat_map(|b| [b.guide_id.clone(), b.sibling_id.clone()])
        .collect();
    assert_eq!(
        tokenise(&port_ids),
        tokenise(&expected_ids),
        "{case}: id cross-reference structure"
    );
    for (port, want) in rig.bones.iter().zip(expected.bones.iter()) {
        assert_eq!(port.name, want.name, "{case}: bone name");
        assert_eq!(port.parent, want.parent, "{case} {}: parent", port.name);
        assert_eq!(port.connect, want.connect, "{case} {}: connect", port.name);
        assert_eq!(port.control, want.control, "{case} {}: control", port.name);
        close_vec(port.head, want.head, "head", case, &mut max_dev);
        close_vec(port.tail, want.tail, "tail", case, &mut max_dev);
        close_vec(port.basis_x, want.basis_x, "basis_x", case, &mut max_dev);
        close_vec(port.basis_y, want.basis_y, "basis_y", case, &mut max_dev);
        close_vec(port.basis_z, want.basis_z, "basis_z", case, &mut max_dev);
        close(
            port.control_scale,
            want.control_scale,
            "control_scale",
            case,
            &mut max_dev,
        );
    }
    println!("{case}: max float deviation {max_dev:.3e}");
}

#[test]
fn parity_create_segment() {
    build_case("create_segment");
}

#[test]
fn parity_create_joint() {
    build_case("create_joint");
}

#[test]
fn parity_create_joint_end() {
    build_case("create_joint_end");
}

#[test]
fn parity_create_skip_zero() {
    build_case("create_skip_zero");
}

#[test]
fn parity_create_skip_tiny() {
    build_case("create_skip_tiny");
}

#[test]
fn parity_create_all_zero() {
    build_case("create_all_zero");
}

#[test]
fn parity_create_joint_end_skip() {
    build_case("create_joint_end_skip");
}

#[test]
fn parity_extend_connect() {
    build_case("extend_connect");
}

#[test]
fn parity_extend_offset() {
    build_case("extend_offset");
}

#[test]
fn parity_controls_assign() {
    build_case("controls_assign");
}

#[test]
fn parity_symmetry_x_create() {
    build_case("symmetry_x_create");
}

#[test]
fn parity_symmetry_x_prefix_preset() {
    build_case("symmetry_x_prefix_preset");
}

#[test]
fn parity_symmetry_y_preserve_side() {
    build_case("symmetry_y_preserve_side");
}

#[test]
fn parity_symmetry_joint_mirror() {
    build_case("symmetry_joint_mirror");
}

#[test]
fn parity_symmetry_x_extend_shared_parent() {
    build_case("symmetry_x_extend_shared_parent");
}

#[test]
fn parity_symmetry_x_extend_named_parent() {
    build_case("symmetry_x_extend_named_parent");
}

#[test]
fn parity_reorient_segment() {
    build_case("reorient_segment");
}

#[test]
fn parity_reorient_zero_blocked() {
    build_case("reorient_zero_blocked");
}

#[test]
fn parity_reorient_joint() {
    build_case("reorient_joint");
}

#[test]
fn parity_reorient_detect_project() {
    build_case("reorient_detect_project");
}

#[test]
fn parity_reorient_first_bone_parent_snap() {
    build_case("reorient_first_bone_parent_snap");
}

#[test]
fn parity_orient_controls() {
    build_case("orient_controls");
}

// ----------------------------------------------------------------------
// Detection fixtures
// ----------------------------------------------------------------------

fn parse_vec3_text(text: &str) -> Vec3 {
    let inner = text
        .strip_prefix('(')
        .and_then(|s| s.strip_suffix(')'))
        .expect("vec3 parens");
    let mut parts = inner.split(',');
    let take = |parts: &mut std::str::Split<'_, char>| {
        parts.next().expect("coord").parse::<f64>().expect("number")
    };
    Vec3::new(take(&mut parts), take(&mut parts), take(&mut parts))
}

fn detect_case(case: &str) {
    let guide = parse_guide(&fixture(&format!("{case}.guide"))).expect("guide parses");
    let detection = detect_chain(&guide.existing, &guide.targets)
        .unwrap_or_else(|e| panic!("{case}: detect refused: {e}"));
    let expected = fixture(&format!("{case}.expected-detect"));
    let mut max_dev = 0.0f64;
    let mut want_points: Vec<Vec3> = Vec::new();
    for line in expected.lines().skip(1) {
        let (key, value) = line.split_once('=').expect("field");
        match key {
            "primary" => assert_eq!(detection.primary.to_text(), value, "{case}: primary"),
            "secondary" => {
                assert_eq!(detection.secondary.to_text(), value, "{case}: secondary")
            }
            "p" => want_points.push(parse_vec3_text(value)),
            "up" => close_vec(
                detection.up,
                parse_vec3_text(value),
                "up",
                case,
                &mut max_dev,
            ),
            "chain_end" => close_vec(
                detection.chain_end,
                parse_vec3_text(value),
                "chain_end",
                case,
                &mut max_dev,
            ),
            "center" => {
                let want = if value == "none" {
                    None
                } else {
                    Some(value.parse::<usize>().expect("center index"))
                };
                assert_eq!(detection.center_index, want, "{case}: center");
            }
            "orientation" => {
                let want = if value == "none" {
                    None
                } else {
                    Some(parse_vec3_text(value))
                };
                match (detection.orientation_point, want) {
                    (None, None) => {}
                    (Some(a), Some(b)) => close_vec(a, b, "orientation", case, &mut max_dev),
                    other => panic!("{case}: orientation presence {other:?}"),
                }
            }
            "bones" => {
                let want: Vec<String> = value.split(',').map(str::to_string).collect();
                assert_eq!(detection.bone_names, want, "{case}: bone order");
            }
            _ => {}
        }
    }
    assert_eq!(
        detection.guide_points.len(),
        want_points.len(),
        "{case}: guide point count"
    );
    for (port, want) in detection.guide_points.iter().zip(want_points.iter()) {
        close_vec(*port, *want, "guide point", case, &mut max_dev);
    }
    println!("{case}: max float deviation {max_dev:.3e}");
}

#[test]
fn parity_detect_along_plus_y() {
    detect_case("detect_along_plus_y");
}

#[test]
fn parity_detect_along_minus_y() {
    detect_case("detect_along_minus_y");
}

#[test]
fn parity_detect_joint_plus_x() {
    detect_case("detect_joint_plus_x");
}

#[test]
fn parity_detect_along_plus_z() {
    detect_case("detect_along_plus_z");
}

#[test]
fn parity_detect_rolled() {
    detect_case("detect_rolled");
}

// ----------------------------------------------------------------------
// Bend + mirror unit fixtures
// ----------------------------------------------------------------------

#[test]
fn parity_bend_values() {
    let text = fixture("bend.expected");
    let mut reference: Vec<Vec3> = Vec::new();
    let mut current_bend: Option<f64> = None;
    let mut expected: Vec<Vec3> = Vec::new();
    let mut max_dev = 0.0f64;
    let mut checked = 0usize;
    let check = |reference: &Vec<Vec3>, bend: f64, expected: &Vec<Vec3>, max_dev: &mut f64| {
        let actual = boneguide::rules::bend_points(reference, bend);
        assert_eq!(actual.len(), expected.len());
        for (a, b) in actual.iter().zip(expected.iter()) {
            close_vec(*a, *b, "bend point", "bend_values", max_dev);
        }
    };
    for line in text.lines() {
        let (key, value) = line.split_once('=').expect("field");
        match key {
            "r" => reference.push(parse_vec3_text(value)),
            "bend" => {
                if let Some(prev) = current_bend.take() {
                    check(&reference, prev, &expected, &mut max_dev);
                    checked += 1;
                    expected.clear();
                }
                current_bend = Some(value.parse::<f64>().expect("bend value"));
            }
            "p" => expected.push(parse_vec3_text(value)),
            _ => {}
        }
    }
    if let Some(prev) = current_bend.take() {
        check(&reference, prev, &expected, &mut max_dev);
        checked += 1;
    }
    assert_eq!(checked, 4, "four bend values measured");
    println!("bend_values: max float deviation {max_dev:.3e}");
}

#[test]
fn parity_mirror_minus_y() {
    let text = fixture("mirror_minus_y.expected");
    let mut points: Vec<Vec3> = Vec::new();
    let mut sibling_points: Vec<Vec3> = Vec::new();
    let mut fields: std::collections::HashMap<String, String> = Default::default();
    for line in text.lines() {
        let (key, value) = line.split_once('=').expect("field");
        match key {
            "p" => points.push(parse_vec3_text(value)),
            "s" => sibling_points.push(parse_vec3_text(value)),
            _ => {
                fields.insert(key.to_string(), value.to_string());
            }
        }
    }
    let mirror = boneguide::rules::mirror_guide(
        &points,
        parse_vec3_text(&fields["up"]),
        boneguide::spec::Axis::parse(&fields["primary"]).expect("primary"),
        boneguide::spec::Axis::parse(&fields["secondary"]).expect("secondary"),
        fields["axis"].chars().next().expect("axis"),
    );
    let mut max_dev = 0.0f64;
    assert_eq!(mirror.points.len(), sibling_points.len());
    for (a, b) in mirror.points.iter().zip(sibling_points.iter()) {
        close_vec(*a, *b, "sibling point", "mirror_minus_y", &mut max_dev);
    }
    close_vec(
        mirror.up,
        parse_vec3_text(&fields["sibling_up"]),
        "sibling up",
        "mirror_minus_y",
        &mut max_dev,
    );
    assert_eq!(mirror.primary.to_text(), fields["sibling_primary"]);
    assert_eq!(mirror.secondary.to_text(), fields["sibling_secondary"]);
    let want_end = if fields["sibling_joint_end"] == "none" {
        None
    } else {
        Some(parse_vec3_text(&fields["sibling_joint_end"]))
    };
    match (mirror.joint_end, want_end) {
        (None, None) => {}
        (Some(a), Some(b)) => close_vec(a, b, "joint end", "mirror_minus_y", &mut max_dev),
        other => panic!("mirror_minus_y: joint end presence {other:?}"),
    }
    println!("mirror_minus_y: max float deviation {max_dev:.3e}");
    let _ = fmt_vec3(Vec3::ZERO);
}
