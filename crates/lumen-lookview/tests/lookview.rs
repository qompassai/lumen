//! Gate tests for lumen-lookview: half validation, half adversarial.

use lumen_lookview::{
    Candidate, Clip, Look, LookError, Mesh, RenderOpts, compare, fixture, pose_at, render,
    render_at,
};

fn opts(look: Look) -> RenderOpts {
    RenderOpts {
        width: 96,
        height: 96,
        look,
        outline: false,
    }
}

// ---------- validation ----------

#[test]
fn every_look_renders_the_fixture() {
    let (mesh, clip) = fixture("a").unwrap();
    for look in Look::all() {
        let img = render_at(&mesh, Some(&clip), 0.3, 1.0, &opts(look)).unwrap();
        assert!(
            img.covered_pixels() > 500,
            "look {} covered only {} px",
            look.name(),
            img.covered_pixels()
        );
    }
}

#[test]
fn looks_actually_differ() {
    let (mesh, _clip) = fixture("a").unwrap();
    let pbr = render(&mesh, &mesh.positions, &opts(Look::Pbr)).unwrap();
    let cel = render(&mesh, &mesh.positions, &opts(Look::Cel)).unwrap();
    let uv = render(&mesh, &mesh.positions, &opts(Look::UvChecker)).unwrap();
    let nrm = render(&mesh, &mesh.positions, &opts(Look::NormalMap)).unwrap();
    assert_ne!(pbr.rgb, cel.rgb);
    assert_ne!(pbr.rgb, uv.rgb);
    assert_ne!(cel.rgb, nrm.rgb);
}

#[test]
fn render_is_deterministic() {
    let (mesh, clip) = fixture("b").unwrap();
    let a = render_at(&mesh, Some(&clip), 0.45, 0.5, &opts(Look::Cel)).unwrap();
    let b = render_at(&mesh, Some(&clip), 0.45, 0.5, &opts(Look::Cel)).unwrap();
    assert_eq!(a.to_bmp(), b.to_bmp());
}

#[test]
fn scrub_at_zero_is_frame_zero_and_loops() {
    let (mesh, clip) = fixture("a").unwrap();
    let at0 = pose_at(&mesh, &clip, 0.0, 1.0).unwrap();
    assert_eq!(at0, clip.frames[0]);
    // One full loop later (8 frames at 8 fps = 1 s) is frame zero again.
    let looped = pose_at(&mesh, &clip, 1.0, 1.0).unwrap();
    assert_eq!(looped, clip.frames[0]);
}

#[test]
fn slow_motion_is_exact_time_scaling() {
    let (mesh, clip) = fixture("c").unwrap();
    let slow = pose_at(&mesh, &clip, 0.8, 0.25).unwrap();
    let early = pose_at(&mesh, &clip, 0.2, 1.0).unwrap();
    assert_eq!(slow, early);
}

#[test]
fn compare_is_synchronized_with_solo_renders() {
    let (ma, ca) = fixture("a").unwrap();
    let (mb, cb) = fixture("b").unwrap();
    let (mc, cc) = fixture("c").unwrap();
    let o = opts(Look::UvChecker);
    let grid = compare(
        &[
            Candidate {
                mesh: &ma,
                clip: Some(&ca),
            },
            Candidate {
                mesh: &mb,
                clip: Some(&cb),
            },
            Candidate {
                mesh: &mc,
                clip: Some(&cc),
            },
        ],
        0.35,
        0.5,
        &o,
    )
    .unwrap();
    assert_eq!((grid.width, grid.height), (288, 96));
    // The middle cell must equal candidate b's solo render at the same
    // time, speed and look — synchronization, not three separate setups.
    let solo = render_at(&mb, Some(&cb), 0.35, 0.5, &o).unwrap();
    for y in 0..96usize {
        for x in 0..96usize {
            let g = ((y * 288) + (96 + x)) * 3;
            let s = (y * 96 + x) * 3;
            assert_eq!(
                grid.rgb[g..g + 3],
                solo.rgb[s..s + 3],
                "cell drift at {x},{y}"
            );
        }
    }
}

#[test]
fn compare_four_uses_two_by_two() {
    let owned: Vec<(Mesh, Clip)> = ["a", "b", "c", "d"]
        .iter()
        .map(|n| fixture(n).unwrap())
        .collect();
    let cands: Vec<Candidate<'_>> = owned
        .iter()
        .map(|(m, c)| Candidate {
            mesh: m,
            clip: Some(c),
        })
        .collect();
    let grid = compare(&cands, 0.0, 1.0, &opts(Look::Clay)).unwrap();
    assert_eq!((grid.width, grid.height), (192, 192));
}

#[test]
fn outline_changes_the_frame() {
    let (mesh, _clip) = fixture("a").unwrap();
    let mut o = opts(Look::Clay);
    let plain = render(&mesh, &mesh.positions, &o).unwrap();
    o.outline = true;
    let outlined = render(&mesh, &mesh.positions, &o).unwrap();
    assert_ne!(plain.rgb, outlined.rgb);
}

// ---------- adversarial ----------

#[test]
fn compare_refuses_one_and_five_candidates() {
    let (m, c) = fixture("a").unwrap();
    let one = [Candidate {
        mesh: &m,
        clip: Some(&c),
    }];
    assert!(matches!(
        compare(&one, 0.0, 1.0, &opts(Look::Pbr)),
        Err(LookError::CandidateCount(1))
    ));
    let owned: Vec<(Mesh, Clip)> = (0..5).map(|_| fixture("a").unwrap()).collect();
    let five: Vec<Candidate<'_>> = owned
        .iter()
        .map(|(mm, cc)| Candidate {
            mesh: mm,
            clip: Some(cc),
        })
        .collect();
    assert!(matches!(
        compare(&five, 0.0, 1.0, &opts(Look::Pbr)),
        Err(LookError::CandidateCount(5))
    ));
}

#[test]
fn scrub_refuses_bad_time_and_speed() {
    let (mesh, clip) = fixture("a").unwrap();
    assert!(matches!(
        pose_at(&mesh, &clip, f32::NAN, 1.0),
        Err(LookError::BadTime(_))
    ));
    assert!(matches!(
        pose_at(&mesh, &clip, -1.0, 1.0),
        Err(LookError::BadTime(_))
    ));
    assert!(matches!(
        pose_at(&mesh, &clip, 0.0, 0.0),
        Err(LookError::BadSpeed(_))
    ));
    assert!(matches!(
        pose_at(&mesh, &clip, 0.0, 99.0),
        Err(LookError::BadSpeed(_))
    ));
}

#[test]
fn render_refuses_broken_meshes() {
    let mut empty = fixture("a").unwrap().0;
    empty.positions.clear();
    assert!(matches!(
        render(&empty, &[], &opts(Look::Pbr)),
        Err(LookError::EmptyMesh)
    ));

    let mut bad_index = fixture("a").unwrap().0;
    let n = bad_index.positions.len() as u32;
    bad_index.indices[0] = n + 5;
    let pose = bad_index.positions.clone();
    assert!(matches!(
        render(&bad_index, &pose, &opts(Look::Pbr)),
        Err(LookError::IndexOutOfRange(_))
    ));

    let mut nan_mesh = fixture("a").unwrap().0;
    nan_mesh.positions[3] = [f32::NAN, 0.0, 0.0];
    let pose = nan_mesh.positions.clone();
    assert!(matches!(
        render(&nan_mesh, &pose, &opts(Look::Pbr)),
        Err(LookError::NonFiniteVertex(3))
    ));
}

#[test]
fn render_refuses_bad_size_and_clip_mismatch() {
    let (mesh, _clip) = fixture("a").unwrap();
    let mut o = opts(Look::Pbr);
    o.width = 4;
    assert!(matches!(
        render(&mesh, &mesh.positions, &o),
        Err(LookError::BadSize(_))
    ));

    let (mesh2, mut clip2) = fixture("b").unwrap();
    clip2.frames[0].pop();
    assert!(matches!(
        pose_at(&mesh2, &clip2, 0.0, 1.0),
        Err(LookError::ClipVertexMismatch { .. })
    ));
}

#[test]
fn unknown_names_are_named_errors() {
    assert!(matches!(
        Look::parse("chrome"),
        Err(LookError::UnknownLook(_))
    ));
    assert!(matches!(fixture("z"), Err(LookError::UnknownFixture(_))));
}
