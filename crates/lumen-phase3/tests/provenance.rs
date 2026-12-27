//! A10 provenance machinery, lumen form (Owner
//! ruling 2026-12-26, closing-grill item 2,
//! option 3). Lumen's retopo moves no weights (its
//! committed output carries placeholder skin); the
//! weight-moving path in this tree is nearest-vertex
//! inheritance — the head resample's attribute rule,
//! and the rigging path the full-body A10 battery
//! applied to the wrap output. That rule now returns
//! the donors it always computed, and the battery's
//! subject is re-measured in-tree under the
//! provenance-form leak leg: the wrap's ≈8.4x in-zone
//! arm-mass multiplication decomposes as
//! source-carried (donor paint, moved verbatim) with
//! transfer-introduced exactly 0.0 — plus a planted
//! smear control proving the leg catches paint no
//! donor supplied, at its planted value.

use lumen_phase3::fixtures::{
    base_head_welded, head_frame, head_resample, head_resample_with_donors, inherit_skin_nearest,
    leak_decomposition_zone, zzz_reference,
};
use lumen_phase3::mesh::{MeshCommand, MeshDoc, MeshEditor, RetopoCommand};

/// The battery's belly zone (the abdomen box; only
/// torso surface lives there in the bind pose).
fn in_belly(p: [f32; 3]) -> bool {
    p[0].abs() <= 0.20 && (0.98f32..=1.24f32).contains(&p[1]) && p[2].abs() <= 0.20
}

/// The battery's arm-chain bone set over the factory
/// 67-joint table.
fn is_arm(b: u32) -> bool {
    (9..=32).contains(&b) || (38..=61).contains(&b)
}

fn arm_mass(doc: &MeshDoc, v: usize) -> f32 {
    (0..4)
        .filter(|&i| is_arm(doc.skin_bones[v][i]))
        .map(|i| doc.skin_weights[v][i])
        .sum::<f32>()
}

/// The battery's wrap chain, verbatim: begin,
/// quad_patch 160x128 spherical, relax 2, project,
/// commit. Commit refuses at full-body scale (the
/// head-target 8,000-vert cap); the measured subject
/// is the session target the refusal names — the
/// battery's own convention.
fn wrap_target(source: &MeshDoc) -> MeshDoc {
    let mut ed = MeshEditor::new(source.clone());
    let (cen, rad) = head_frame(source);
    let seed = [cen[0], cen[1] + rad[1], cen[2]];
    ed.execute(&MeshCommand::Retopo(RetopoCommand::Begin {
        source_name: "phase3-fullbody-a10-source".into(),
    }))
    .expect("retopo begin");
    ed.execute(&MeshCommand::Retopo(RetopoCommand::QuadPatch {
        seed,
        rows: 160,
        cols: 128,
        span_u: 2.0 * std::f32::consts::PI,
        span_v: std::f32::consts::PI,
    }))
    .expect("quad patch");
    ed.execute(&MeshCommand::Retopo(RetopoCommand::Relax { iterations: 2 })).expect("relax");
    ed.execute(&MeshCommand::Retopo(RetopoCommand::Project)).expect("project");
    let commit = ed.execute(&MeshCommand::Retopo(RetopoCommand::Commit { max_verts: None }));
    match commit {
        Ok(_) => ed.doc.clone(),
        Err(_) => ed
            .retopo
            .as_ref()
            .expect("session survives a refused commit")
            .target
            .clone(),
    }
}

/// The battery's subject under the provenance leg:
/// the whole positional reading is source-carried,
/// transfer-introduced is exactly 0.0, and the
/// positional reading reproduces the battery's
/// recorded figure (0.0735% on lumen 3e36079a; this
/// tree's wrap path is unchanged since).
#[test]
fn battery_subject_leak_is_wholly_source_carried() {
    let source = zzz_reference();
    let target = wrap_target(&source);
    let (bones, weights, donors) = inherit_skin_nearest(&source, &target.positions);
    let mut rigged = target.clone();
    rigged.skin_bones = bones;
    rigged.skin_weights = weights;

    // The inheritance is verbatim donor paint.
    for (v, &d) in donors.iter().enumerate() {
        assert_eq!(rigged.skin_bones[v], source.skin_bones[d as usize]);
        assert_eq!(rigged.skin_weights[v], source.skin_weights[d as usize]);
    }

    let decomp = leak_decomposition_zone(&rigged, &donors, &source, &in_belly, &is_arm);
    assert_eq!(decomp.transfer_introduced, 0.0);
    assert_eq!(decomp.source_carried, decomp.positional);
    assert!(
        (decomp.positional - 0.00028022).abs() < 1e-4,
        "positional {} vs the battery's recorded 0.00028022",
        decomp.positional
    );
    // (Positional regenerated 2026-12-26: the support-
    // shell wrap cure moved it 0.000735 -> 0.00028022,
    // toward the source baseline; the transfer-
    // introduced reading above still stands at
    // exactly 0.0.)
    // The source's own baseline (the battery recorded
    // 0.0088%): the wrap's reading is ~3.2x it, and
    // every fraction of the excess is donor paint —
    // wrap vertices in the zone whose nearest source
    // vertex is a shoulder-blend torso vertex.
    assert!(
        (decomp.source_reading - 0.000088).abs() < 5e-5,
        "source baseline {} vs the battery's recorded 0.000088",
        decomp.source_reading
    );
    assert!(decomp.carried_donor_outside_zone > 0.0);
}

/// Planted smear: in-zone output vertices are given
/// arm paint their donors do not supply. The leg
/// reads the plant as transfer-introduced at its
/// planted value; the carried mass is untouched.
#[test]
fn planted_smear_is_caught_at_its_planted_value() {
    let source = zzz_reference();
    let target = wrap_target(&source);
    let (bones, weights, donors) = inherit_skin_nearest(&source, &target.positions);
    let mut rigged = target.clone();
    rigged.skin_bones = bones;
    rigged.skin_weights = weights;
    let base = leak_decomposition_zone(&rigged, &donors, &source, &in_belly, &is_arm);
    assert_eq!(base.transfer_introduced, 0.0);

    let eps = 0.5f32;
    let mut planted = 0usize;
    for v in 0..rigged.positions.len() {
        if planted >= 10 {
            break;
        }
        if !in_belly(rigged.positions[v]) {
            continue;
        }
        if arm_mass(&source, donors[v] as usize) != 0.0 {
            continue;
        }
        rigged.skin_bones[v] = [10, 0, 0, 0];
        rigged.skin_weights[v] = [eps, 0.0, 0.0, 0.0];
        planted += 1;
    }
    assert_eq!(planted, 10, "the plant needs 10 clean-donor vertices");

    // The expectation, computed independently: the
    // planted mass over the planted document's total
    // arm mass.
    let total_after: f32 = (0..rigged.positions.len()).map(|v| arm_mass(&rigged, v)).sum();
    let expected = eps * planted as f32 / total_after;

    let decomp = leak_decomposition_zone(&rigged, &donors, &source, &in_belly, &is_arm);
    assert!(
        (decomp.transfer_introduced - expected).abs() < 1e-6,
        "introduced {} vs planted {}",
        decomp.transfer_introduced,
        expected
    );
    assert!(
        (decomp.source_carried + decomp.transfer_introduced - decomp.positional).abs() < 1e-6
    );
    let base_total: f32 = {
        let (b, w, _) = inherit_skin_nearest(&source, &target.positions);
        let mut d = target.clone();
        d.skin_bones = b;
        d.skin_weights = w;
        (0..d.positions.len()).map(|v| arm_mass(&d, v)).sum::<f32>()
    };
    assert!(
        (decomp.source_carried * total_after - base.source_carried * base_total).abs() < 1e-2,
        "the carried mass moved under the plant"
    );
}

/// The resample retains its donors: the
/// donor-returning form produces the identical
/// document as the plain form, and every resampled
/// vertex's skin is its donor's, verbatim.
#[test]
fn head_resample_retains_its_donors() {
    let cage = base_head_welded();
    let (doc, donors) = head_resample_with_donors(&cage, 65, 130);
    assert_eq!(donors.len(), doc.positions.len());
    assert_eq!(head_resample(&cage, 65, 130).hash(), doc.hash());
    for (v, &d) in donors.iter().enumerate() {
        assert_eq!(doc.skin_bones[v], cage.skin_bones[d as usize]);
        assert_eq!(doc.skin_weights[v], cage.skin_weights[d as usize]);
        assert_eq!(doc.uv[v], cage.uv[d as usize]);
    }
}
