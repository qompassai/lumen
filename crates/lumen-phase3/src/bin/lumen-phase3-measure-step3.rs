//! Step 3 gate measurement: fixtures + gate (a) legs for the
//! sculpt script, gate (b) retopo + A10, gate (c) UV on the
//! retopo output and the ZZZ Class A reference proxy, replay
//! 5/5 for the retopo+UV sequences. One JSON document out;
//! argv[1] = path for the fixture-class head still (BMP).
use lumen_phase3::fixtures::*;
use lumen_phase3::mesh::{MeshCommand, MeshEditor};
use lumen_phase3::step3::{shape_census, uv_metrics};
use std::collections::HashMap;

fn symmetry_error(base: &lumen_phase3::mesh::MeshDoc, sculpted: &lumen_phase3::mesh::MeshDoc) -> (f32, usize) {
    // Pair each base vertex with its mirror across x = centre:
    // quantised position map of the base, mirror key lookup.
    let (cen, rad) = head_frame(base);
    let key = |p: [f32; 3]| -> (i64, i64, i64) {
        (
            (p[0] * 20000.0).round() as i64,
            (p[1] * 20000.0).round() as i64,
            (p[2] * 20000.0).round() as i64,
        )
    };
    let mut index: HashMap<(i64, i64, i64), usize> = HashMap::new();
    for (i, p) in base.positions.iter().enumerate() {
        index.insert(key(*p), i);
    }
    let mut max_div = 0.0f32;
    let mut paired = 0usize;
    for (i, p) in base.positions.iter().enumerate() {
        let mirror = [2.0 * cen[0] - p[0], p[1], p[2]];
        if let Some(&j) = index.get(&key(mirror)) {
            paired += 1;
            let di = [
                sculpted.positions[i][0] - p[0],
                sculpted.positions[i][1] - p[1],
                sculpted.positions[i][2] - p[2],
            ];
            let pj = base.positions[j];
            let dj = [
                sculpted.positions[j][0] - pj[0],
                sculpted.positions[j][1] - pj[1],
                sculpted.positions[j][2] - pj[2],
            ];
            // Mirror of dj across the centre plane.
            let mdj = [-dj[0], dj[1], dj[2]];
            let div = ((di[0] - mdj[0]).powi(2) + (di[1] - mdj[1]).powi(2) + (di[2] - mdj[2]).powi(2)).sqrt();
            if div > max_div {
                max_div = div;
            }
        }
    }
    (max_div / (2.0 * rad[0]), paired)
}

fn main() {
    let mut out = serde_json::Map::new();
    // Fixtures.
    let cage = base_head_cage();
    let cage_census = shape_census(&cage);
    let (fixture_ed, level) = base_head_fixture();
    out.insert("factory_fixture_sha256".into(), factory_fixture_sha256().into());
    out.insert("cage_verts".into(), cage.positions.len().into());
    out.insert("cage_boundary_edges".into(), cage_census.boundary_edges.into());
    out.insert("fixture_verts".into(), fixture_ed.doc.vertex_count().into());
    out.insert("fixture_level".into(), level.into());
    out.insert("fixture_hash".into(), fixture_ed.doc.hash().into());

    // Gate (a) legs on the sculpt script.
    let (sculpted, slevel) = run_sculpt_script();
    let sc = shape_census(&sculpted.doc);
    let (sym, paired) = symmetry_error(&fixture_ed.doc, &sculpted.doc);
    out.insert("sculpt_level".into(), slevel.into());
    out.insert("sculpt_hash".into(), sculpted.doc.hash().into());
    out.insert("sculpt_non_manifold_edges".into(), sc.non_manifold_edges.into());
    out.insert("sculpt_boundary_edges".into(), sc.boundary_edges.into());
    out.insert("sculpt_degenerate_faces".into(), sc.degenerate_faces.into());
    out.insert("sculpt_verts_unchanged".into(), (sc.verts == fixture_ed.doc.vertex_count()).into());
    out.insert("symmetry_error_frac_of_head_width".into(), (sym as f64).into());
    out.insert("symmetry_paired_verts".into(), paired.into());

    // Replay 5/5 of the sculpt script.
    let want = sculpted.doc.canonical_bytes();
    let mut ok = 0;
    for _ in 0..5 {
        let (r, _) = run_sculpt_script();
        if r.doc.canonical_bytes() == want {
            ok += 1;
        }
    }
    out.insert("sculpt_replay".into(), format!("{ok}/5").into());

    // Still (fixture class).
    if let Some(path) = std::env::args().nth(1) {
        let bmp = render_still_bmp(&sculpted.doc, 320, 320);
        std::fs::write(&path, &bmp).expect("write still");
        out.insert("still_path".into(), path.into());
        out.insert("still_bytes".into(), bmp.len().into());
    }

    // Gate (b): retopo the sculpt.
    let (mut retopo_ed, _) = run_sculpt_script();
    retopo_script(&mut retopo_ed).expect("retopo script");
    let rc = shape_census(&retopo_ed.doc);
    out.insert("retopo_verts".into(), rc.verts.into());
    out.insert("retopo_faces".into(), rc.faces.into());
    out.insert("retopo_quads".into(), rc.quads.into());
    out.insert("retopo_quad_ratio".into(), (rc.quad_ratio as f64).into());
    out.insert("retopo_non_manifold_edges".into(), rc.non_manifold_edges.into());
    out.insert("retopo_boundary_edges".into(), rc.boundary_edges.into());
    out.insert("retopo_degenerate_faces".into(), rc.degenerate_faces.into());
    out.insert("retopo_hash".into(), retopo_ed.doc.hash().into());
    let a10 = a10_head_gate(&retopo_ed.doc);
    out.insert("a10_head_angle_errors_deg".into(), serde_json::json!(a10.head_angle_errors_deg));
    out.insert("a10_leak_pct".into(), (a10.leak_pct as f64).into());
    out.insert("a10_census_diff".into(), a10.census_diff.into());
    out.insert("a10_joint_count".into(), a10.joint_count.into());

    // Replay 5/5 of retopo+UV from the sculpt.
    let retopo_hash = retopo_ed.doc.hash();
    let mut ok = 0;
    for _ in 0..5 {
        let (mut r, _) = run_sculpt_script();
        retopo_script(&mut r).expect("retopo replay");
        if r.doc.hash() == retopo_hash {
            ok += 1;
        }
    }
    out.insert("retopo_replay".into(), format!("{ok}/5").into());

    // Gate (c) on the retopo output.
    let mut uv_ed = {
        let (mut r, _) = run_sculpt_script();
        retopo_script(&mut r).expect("retopo for uv");
        r
    };
    uv_script_head(&mut uv_ed).expect("uv script head");
    let m = uv_metrics(&uv_ed.doc, 1000.0, 0.01, &[]);
    out.insert("uv_head_charts".into(), serde_json::json!(
        m.charts.iter().map(|c| serde_json::json!({
            "chart": c.chart, "faces": c.faces, "density_px_per_mm": c.density_px_per_mm,
            "mean_abs_log2": c.mean_abs_log2, "p95_abs_log2": c.p95_abs_log2,
        })).collect::<Vec<_>>()));
    // Face chart = chart whose faces' centroid is most frontal.
    let (cen, _rad) = head_frame(&uv_ed.doc);
    let chart_list = lumen_phase3::step3::charts(&uv_ed.doc);
    let mut face_chart = 0usize;
    let mut best_z = f32::MIN;
    for (ci, comp) in chart_list.iter().enumerate() {
        let mut cz = 0.0f32;
        for &fi in comp {
            let f = &uv_ed.doc.faces[fi];
            let mut c = [0.0f32; 3];
            for &v in f {
                let p = uv_ed.doc.positions[v as usize];
                c = [c[0] + p[0] / f.len() as f32, c[1] + p[1] / f.len() as f32, c[2] + p[2] / f.len() as f32];
            }
            cz += c[2] - cen[2];
        }
        if cz > best_z {
            best_z = cz;
            face_chart = ci;
        }
    }
    out.insert("uv_head_face_chart".into(), face_chart.into());
    out.insert("uv_head_face_density".into(), (m.charts[face_chart].density_px_per_mm as f64).into());
    out.insert("uv_head_density_ratio".into(), (m.density_ratio as f64).into());
    out.insert("uv_head_mean_abs_log2".into(), (m.mean_abs_log2 as f64).into());
    out.insert("uv_head_p95_abs_log2".into(), (m.p95_abs_log2 as f64).into());
    out.insert("uv_head_flipped".into(), m.flipped.into());
    out.insert("uv_head_overlaps".into(), m.overlaps_outside_groups.into());
    out.insert("uv_head_occupancy".into(), (m.occupancy as f64).into());
    out.insert("uv_head_hash".into(), uv_ed.doc.hash().into());

    // Replay 5/5 of the UV sequence.
    let uv_hash = uv_ed.doc.hash();
    let mut ok = 0;
    for _ in 0..5 {
        let (mut r, _) = run_sculpt_script();
        retopo_script(&mut r).expect("retopo for uv replay");
        uv_script_head(&mut r).expect("uv replay");
        if r.doc.hash() == uv_hash {
            ok += 1;
        }
    }
    out.insert("uv_replay".into(), format!("{ok}/5").into());

    // Intermediate dump: head + gate-(b) numbers land on disk
    // before the ZZZ leg runs, so a ZZZ failure never hides
    // them.
    {
        let partial = serde_json::to_string_pretty(&serde_json::Value::Object(out.clone())).unwrap();
        let path = std::env::args().nth(2).unwrap_or_else(|| "measure-step3-head.json".to_string());
        std::fs::write(&path, &partial).expect("write head partial");
    }

    // Gate (c) on the ZZZ Class A reference proxy.
    let zzz = zzz_reference();
    out.insert("zzz_verts".into(), zzz.vertex_count().into());
    out.insert("zzz_faces".into(), zzz.faces.len().into());
    out.insert("zzz_hash".into(), zzz.hash().into());
    let mut zed = MeshEditor::new(zzz);
    let zseams = lumen_phase3::fixtures::closed_chart_seam_edges(&zed.doc);
    out.insert("zzz_seam_edges".into(), zseams.len().into());
    if !zseams.is_empty() {
        zed.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::SeamMark { edges: zseams })).expect("zzz seams");
    }
    zed.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::Unwrap { iterations: 0 })).expect("zzz unwrap");
    zed.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::Pack { margin: 0.01, target_resolution: 2048 })).expect("zzz pack");
    zed.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::Repair {
        defects: vec!["flipped".into(), "out_of_range".into()],
        overlap_groups: Vec::new(),
    })).expect("zzz repair");
    let zm = uv_metrics(&zed.doc, 1000.0, 0.01, &[]);
    out.insert("zzz_charts".into(), serde_json::json!(
        zm.charts.iter().map(|c| serde_json::json!({
            "chart": c.chart, "faces": c.faces, "area_world": c.area_world,
            "density_px_per_mm": c.density_px_per_mm,
            "mean_abs_log2": c.mean_abs_log2, "p95_abs_log2": c.p95_abs_log2,
        })).collect::<Vec<_>>()));
    let major: Vec<f32> = zm.charts.iter().filter(|c| c.area_world >= 0.02).map(|c| c.density_px_per_mm).collect();
    out.insert("zzz_body_garment_min_density".into(), (major.iter().copied().fold(f32::MAX, f32::min) as f64).into());
    out.insert("zzz_density_ratio".into(), (zm.density_ratio as f64).into());
    out.insert("zzz_mean_abs_log2".into(), (zm.mean_abs_log2 as f64).into());
    out.insert("zzz_p95_abs_log2".into(), (zm.p95_abs_log2 as f64).into());
    out.insert("zzz_flipped".into(), zm.flipped.into());
    out.insert("zzz_overlaps".into(), zm.overlaps_outside_groups.into());
    out.insert("zzz_occupancy".into(), (zm.occupancy as f64).into());

    println!("{}", serde_json::to_string_pretty(&serde_json::Value::Object(out)).unwrap());
}
