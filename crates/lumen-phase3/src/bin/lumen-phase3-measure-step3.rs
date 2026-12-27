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
    let m = uv_metrics(&uv_ed.doc, 1000.0, 0.01, &[], None);
    out.insert("uv_head_charts".into(), serde_json::json!(
        m.charts.iter().map(|c| serde_json::json!({
            "chart": c.chart, "faces": c.faces, "area_world": c.area_world, "area_uv": c.area_uv,
            "density_px_per_mm": c.density_px_per_mm,
            "density_region_px_per_mm": c.density_region_px_per_mm,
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
    out.insert("uv_head_face_density_region".into(), (m.charts[face_chart].density_region_px_per_mm as f64).into());
    out.insert("uv_head_density_ratio".into(), (m.density_ratio as f64).into());
    out.insert("uv_head_density_ratio_region".into(), (m.density_ratio_region as f64).into());
    out.insert("uv_head_mean_abs_log2".into(), (m.mean_abs_log2 as f64).into());
    out.insert("uv_head_p95_abs_log2".into(), (m.p95_abs_log2 as f64).into());
    out.insert("uv_head_flipped".into(), m.flipped.into());
    out.insert("uv_head_overlaps".into(), m.overlaps_outside_groups.into());
    out.insert("uv_head_occupancy".into(), (m.occupancy as f64).into());
    out.insert("uv_head_occupancy_by_region".into(), serde_json::json!(m.occupancy_by_region.iter().map(|(r, a)| serde_json::json!({"region": r, "occupancy": a})).collect::<Vec<_>>()));
    out.insert("uv_head_atlases".into(), m.atlases.into());
    out.insert("uv_head_atlases_by_region".into(), serde_json::json!(m.atlases_by_region.iter().map(|(r, k)| serde_json::json!({"region": r, "atlases": k})).collect::<Vec<_>>()));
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
    let zfb = lumen_phase3::step3::seam_feedback_unwrap(&mut zed.doc, 0, lumen_phase3::step3::SEAM_FEEDBACK_MAX_ROUNDS, 0.01);
    zed.doc.refresh_digest();
    out.insert("zzz_fb_rounds".into(), zfb.rounds.into());
    out.insert("zzz_fb_splits".into(), zfb.splits.into());
    out.insert("zzz_fb_charts_before".into(), zfb.charts_before.into());
    out.insert("zzz_fb_charts_after".into(), zfb.charts_after.into());
    out.insert("zzz_fb_defective_charts".into(), zfb.defective_charts.into());
    out.insert("zzz_fb_flipped".into(), zfb.flipped.into());
    out.insert("zzz_fb_zero_area".into(), zfb.zero_area.into());
    out.insert("zzz_fb_overlaps".into(), zfb.overlaps.into());
    out.insert("zzz_fb_distorted_charts".into(), zfb.distorted_charts.into());
    out.insert("zzz_fb_occupancy".into(), (zfb.occupancy as f64).into());
    out.insert("zzz_fb_legs_pass".into(), zfb.legs_pass.into());
    out.insert("zzz_fb_returned_round".into(), zfb.returned_round.into());
    out.insert("zzz_fb_rounds_detail".into(), serde_json::json!(zfb.rounds_detail.iter().map(|r| serde_json::json!({"charts": r.charts, "flipped": r.flipped, "zero_area": r.zero_area, "overlaps": r.overlaps, "distorted_charts": r.distorted_charts, "occupancy": r.occupancy, "mean_abs_log2": r.mean_abs_log2, "p95_abs_log2": r.p95_abs_log2})).collect::<Vec<_>>()));
    zed.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::Pack { margin: 0.01, target_resolution: 2048 })).expect("zzz pack");
    zed.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::Repair {
        defects: vec!["flipped".into(), "out_of_range".into()],
        overlap_groups: Vec::new(),
    })).expect("zzz repair");
    let zm = uv_metrics(&zed.doc, 1000.0, 0.01, &[], None);
    out.insert("zzz_charts".into(), serde_json::json!(
        zm.charts.iter().map(|c| serde_json::json!({
            "chart": c.chart, "faces": c.faces, "area_world": c.area_world, "area_uv": c.area_uv,
            "density_px_per_mm": c.density_px_per_mm,
            "density_region_px_per_mm": c.density_region_px_per_mm,
            "mean_abs_log2": c.mean_abs_log2, "p95_abs_log2": c.p95_abs_log2,
        })).collect::<Vec<_>>()));
    let major: Vec<f32> = zm.charts.iter().filter(|c| c.area_world >= 0.02).map(|c| c.density_px_per_mm).collect();
    out.insert("zzz_body_garment_min_density".into(), (major.iter().copied().fold(f32::MAX, f32::min) as f64).into());
    let major_r: Vec<f32> = zm.charts.iter().filter(|c| c.area_world >= 0.02).map(|c| c.density_region_px_per_mm).collect();
    out.insert("zzz_body_garment_min_density_region".into(), (major_r.iter().copied().fold(f32::MAX, f32::min) as f64).into());
    out.insert("zzz_density_ratio".into(), (zm.density_ratio as f64).into());
    out.insert("zzz_density_ratio_region".into(), (zm.density_ratio_region as f64).into());
    out.insert("zzz_mean_abs_log2".into(), (zm.mean_abs_log2 as f64).into());
    out.insert("zzz_p95_abs_log2".into(), (zm.p95_abs_log2 as f64).into());
    out.insert("zzz_flipped".into(), zm.flipped.into());
    out.insert("zzz_overlaps".into(), zm.overlaps_outside_groups.into());
    out.insert("zzz_occupancy".into(), (zm.occupancy as f64).into());
    out.insert("zzz_occupancy_by_region".into(), serde_json::json!(zm.occupancy_by_region.iter().map(|(r, a)| serde_json::json!({"region": r, "occupancy": a})).collect::<Vec<_>>()));

    // Gate (c) on the true Class A reference (external
    // fixture, argv[3]): the identical pipeline as the proxy
    // leg above (tiered seams, unwrap, pack, repair, the same
    // metric call), plus per-region and pooled-density
    // readings taken from the same packed document.
    if let Some(ref_path) = std::env::args().nth(3) {
        let (rdoc, face_part) = lumen_phase3::fixtures::reference_from_fixture_json(&ref_path);
        out.insert("ref_path".into(), ref_path.clone().into());
        out.insert("ref_doc_verts".into(), rdoc.vertex_count().into());
        out.insert("ref_faces".into(), rdoc.faces.len().into());
        out.insert("ref_hash".into(), rdoc.hash().into());
        let mut red = MeshEditor::new(rdoc);
        let rseams = lumen_phase3::fixtures::closed_chart_seam_edges(&red.doc);
        out.insert("ref_seam_edges".into(), rseams.len().into());
        if !rseams.is_empty() {
            red.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::SeamMark { edges: rseams })).expect("ref seams");
        }
        let region_id_of_name = |name: &str| -> usize {
            if name.contains('\u{989c}') || name.contains('\u{9854}') { 0 }
            else if name.contains('\u{9aee}') || name.contains('\u{9aea}') { 1 }
            else if name == "\u{4f53}" { 2 }
            else if name.contains('\u{808c}') { 3 }
            else { 4 }
        };
        let face_regions: Vec<usize> = face_part.iter().map(|n| region_id_of_name(n.as_str())).collect();
        let rfb = lumen_phase3::step3::seam_feedback_unwrap_regions_multi(&mut red.doc, 0, lumen_phase3::step3::SEAM_FEEDBACK_MAX_ROUNDS, 0.01, Some(&face_regions), 1000.0, 8.0);
        red.doc.refresh_digest();
        out.insert("ref_fb_rounds".into(), rfb.rounds.into());
        out.insert("ref_fb_splits".into(), rfb.splits.into());
        out.insert("ref_fb_charts_before".into(), rfb.charts_before.into());
        out.insert("ref_fb_charts_after".into(), rfb.charts_after.into());
        out.insert("ref_fb_defective_charts".into(), rfb.defective_charts.into());
        out.insert("ref_fb_flipped".into(), rfb.flipped.into());
        out.insert("ref_fb_zero_area".into(), rfb.zero_area.into());
        out.insert("ref_fb_overlaps".into(), rfb.overlaps.into());
    out.insert("ref_fb_distorted_charts".into(), rfb.distorted_charts.into());
        out.insert("ref_fb_occupancy".into(), (rfb.occupancy as f64).into());
        out.insert("ref_fb_occupancy_by_region".into(), serde_json::json!(rfb.occupancy_by_region.iter().map(|(r, a)| serde_json::json!({"region": r, "occupancy": a})).collect::<Vec<_>>()));
        out.insert("ref_fb_legs_pass".into(), rfb.legs_pass.into());
        out.insert("ref_fb_returned_round".into(), rfb.returned_round.into());
    out.insert("ref_fb_rounds_detail".into(), serde_json::json!(rfb.rounds_detail.iter().map(|r| serde_json::json!({"charts": r.charts, "flipped": r.flipped, "zero_area": r.zero_area, "overlaps": r.overlaps, "distorted_charts": r.distorted_charts, "occupancy": r.occupancy, "mean_abs_log2": r.mean_abs_log2, "p95_abs_log2": r.p95_abs_log2})).collect::<Vec<_>>()));
        red.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::PackRegions { margin: 0.01, target_resolution: 2048, face_regions: face_regions.clone(), atlas_target_px_per_mm: Some(8.0), atlas_mm_per_unit: Some(1000.0) })).expect("ref pack regions");
        // Pre-repair reading: the same metric call on the
        // packed document before repair runs, plus the
        // flipped-face census (chart + material per face).
        let pre = uv_metrics(&red.doc, 1000.0, 0.01, &[], None);
        out.insert("ref_pre_flipped".into(), pre.flipped.into());
        out.insert("ref_pre_p95_abs_log2".into(), (pre.p95_abs_log2 as f64).into());
        out.insert("ref_pre_mean_abs_log2".into(), (pre.mean_abs_log2 as f64).into());
        out.insert("ref_pre_overlaps".into(), pre.overlaps_outside_groups.into());
        out.insert("ref_pre_occupancy".into(), (pre.occupancy as f64).into());
        {
            let chart_list_pre = lumen_phase3::step3::charts(&red.doc);
            let mut face_chart: Vec<usize> = vec![0; red.doc.faces.len()];
            for (ci, comp) in chart_list_pre.iter().enumerate() {
                for &fi in comp { face_chart[fi] = ci; }
            }
            let flipped_faces: Vec<serde_json::Value> = (0..red.doc.faces.len())
                .filter(|&fi| lumen_phase3::step3::uv_signed_area(&red.doc.uv, &red.doc.faces[fi]) < 0.0)
                .take(200)
                .map(|fi| serde_json::json!({
                    "face": fi, "chart": face_chart[fi], "material": face_part[fi],
                }))
                .collect();
            out.insert("ref_pre_flipped_faces".into(), serde_json::json!(flipped_faces));
            let mut chart_flip: std::collections::BTreeMap<usize, (usize, usize)> = std::collections::BTreeMap::new();
            for (ci, comp) in chart_list_pre.iter().enumerate() {
                let fl = comp.iter().filter(|&&fi| lumen_phase3::step3::uv_signed_area(&red.doc.uv, &red.doc.faces[fi]) < 0.0).count();
                if fl > 0 { chart_flip.insert(ci, (fl, comp.len())); }
            }
            out.insert("ref_pre_chart_flips".into(), serde_json::json!(
                chart_flip.iter().map(|(ci, (fl, n))| serde_json::json!({"chart": ci, "flipped": fl, "faces": n})).collect::<Vec<_>>()));
            // Boundary topology per chart: boundary verts,
            // boundary-graph components, irregular-degree
            // boundary verts (closed chart: no boundary).
            let mut topo: Vec<serde_json::Value> = Vec::new();
            for (ci, comp) in chart_list_pre.iter().enumerate() {
                let mut ecount: std::collections::BTreeMap<(u32, u32), usize> = std::collections::BTreeMap::new();
                for &fi in comp {
                    let f = &red.doc.faces[fi];
                    for k in 0..f.len() {
                        let (a, b) = (f[k], f[(k + 1) % f.len()]);
                        *ecount.entry(if a < b { (a, b) } else { (b, a) }).or_default() += 1;
                    }
                }
                let mut badj: std::collections::BTreeMap<u32, Vec<u32>> = std::collections::BTreeMap::new();
                for ((a, b), c) in &ecount {
                    if *c == 1 {
                        badj.entry(*a).or_default().push(*b);
                        badj.entry(*b).or_default().push(*a);
                    }
                }
                let irregular = badj.values().filter(|v| v.len() != 2).count();
                let mut seen: std::collections::BTreeSet<u32> = std::collections::BTreeSet::new();
                let mut comps = 0usize;
                for &start in badj.keys() {
                    if seen.contains(&start) { continue; }
                    comps += 1;
                    let mut stack = vec![start];
                    seen.insert(start);
                    while let Some(x) = stack.pop() {
                        for &y in &badj[&x] {
                            if seen.insert(y) { stack.push(y); }
                        }
                    }
                }
                topo.push(serde_json::json!({
                    "chart": ci, "boundary_verts": badj.len(),
                    "boundary_components": comps, "irregular_boundary_verts": irregular,
                }));
            }
            out.insert("ref_chart_topo".into(), serde_json::json!(topo));
        }
        let repair_result = red.execute(&MeshCommand::Uv(lumen_phase3::mesh::UvCommand::Repair {
            defects: vec!["flipped".into(), "out_of_range".into()],
            overlap_groups: Vec::new(),
        }));
        match &repair_result {
            Ok(_) => { out.insert("ref_repair_ok".into(), true.into()); }
            Err(e) => {
                out.insert("ref_repair_ok".into(), false.into());
                out.insert("ref_repair_error".into(), e.clone().into());
            }
        }
        // Chart regions for the per-region density leg:
        // each chart's dominant material (by face count),
        // classified by the same region map used below.
        let region_id_of = |name: &str| -> usize {
            if name.contains('\u{989c}') || name.contains('\u{9854}') { 0 }
            else if name.contains('\u{9aee}') || name.contains('\u{9aea}') { 1 }
            else if name == "\u{4f53}" { 2 }
            else if name.contains('\u{808c}') { 3 }
            else { 4 }
        };
        let chart_list_rm = lumen_phase3::step3::charts(&red.doc);
        let chart_regions: Vec<usize> = chart_list_rm.iter().map(|comp| {
            let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
            for &fi in comp { *counts.entry(face_part[fi].as_str()).or_default() += 1; }
            let dom = counts.iter().max_by_key(|&(_, &n)| n).map(|(n, _)| *n).unwrap_or("");
            region_id_of(dom)
        }).collect();
        let rm = uv_metrics(&red.doc, 1000.0, 0.01, &[], Some(&chart_regions));
        // Per-chart dominant material + region; pooled
        // density = the chart's texel density in the packed
        // atlas as it lies (2048 px over the unit square).
        let region_of = |name: &str| -> &'static str {
            if name.contains('颜') || name.contains('顔') { "face" }
            else if name.contains('髮') || name.contains('髪') { "hair" }
            else if name == "体" { "body" }
            else if name.contains('肌') { "skin" }
            else { "other" }
        };
        let chart_list = lumen_phase3::step3::charts(&red.doc);
        let mut ref_charts = Vec::new();
        let mut pooled: Vec<f32> = Vec::new();
        let mut region_min: std::collections::BTreeMap<&str, f32> = std::collections::BTreeMap::new();
        let mut region_pooled_min: std::collections::BTreeMap<&str, f32> = std::collections::BTreeMap::new();
        let mut face_min_region = f32::MAX;
        let mut body_garment_min_region = f32::MAX;
        for (ci, c) in rm.charts.iter().enumerate() {
            let comp = &chart_list[ci];
            let mut counts: std::collections::BTreeMap<&str, usize> = std::collections::BTreeMap::new();
            for &fi in comp { *counts.entry(face_part[fi].as_str()).or_default() += 1; }
            let dom = counts.iter().max_by_key(|&(_, &n)| n).map(|(n, _)| *n).unwrap_or("");
            let region = region_of(dom);
            let uv_area_total: f32 = comp.iter().map(|&fi| lumen_phase3::step3::uv_area(&red.doc.uv, &red.doc.faces[fi])).sum();
            let d_pooled = if c.area_world > 0.0 { 2048.0 * (uv_area_total / c.area_world).sqrt() / 1000.0 } else { 0.0 };
            pooled.push(d_pooled);
            let e = region_min.entry(region).or_insert(f32::MAX);
            if c.density_px_per_mm > 0.0 && c.density_px_per_mm < *e { *e = c.density_px_per_mm; }
            let e2 = region_pooled_min.entry(region).or_insert(f32::MAX);
            if d_pooled > 0.0 && d_pooled < *e2 { *e2 = d_pooled; }
            if c.density_region_px_per_mm > 0.0 {
                if region == "face" && c.density_region_px_per_mm < face_min_region { face_min_region = c.density_region_px_per_mm; }
                if (region == "body" || region == "skin") && c.area_world >= 0.02 && c.density_region_px_per_mm < body_garment_min_region { body_garment_min_region = c.density_region_px_per_mm; }
            }
            ref_charts.push(serde_json::json!({
                "chart": c.chart, "faces": c.faces, "area_world": c.area_world, "area_uv": c.area_uv,
                "material": dom, "region": region,
                "density_px_per_mm": c.density_px_per_mm, "density_pooled": d_pooled,
                "density_region_px_per_mm": c.density_region_px_per_mm,
                "mean_abs_log2": c.mean_abs_log2, "p95_abs_log2": c.p95_abs_log2,
            }));
        }
        out.insert("ref_charts".into(), serde_json::json!(ref_charts));
        let major: Vec<f32> = rm.charts.iter().filter(|c| c.area_world >= 0.02).map(|c| c.density_px_per_mm).collect();
        out.insert("ref_body_garment_min_density".into(), (major.iter().copied().fold(f32::MAX, f32::min) as f64).into());
        let major_p: Vec<f32> = rm.charts.iter().zip(pooled.iter()).filter(|(c, _)| c.area_world >= 0.02).map(|(_, &p)| p).collect();
        out.insert("ref_body_garment_min_density_pooled".into(), (major_p.iter().copied().fold(f32::MAX, f32::min) as f64).into());
        let pmax = pooled.iter().copied().fold(f32::MIN, f32::max);
        let pmin = pooled.iter().copied().filter(|d| *d > 0.0).fold(f32::MAX, f32::min);
        out.insert("ref_density_ratio_pooled".into(), ((pmax / pmin) as f64).into());
        out.insert("ref_region_min_density".into(), serde_json::json!(region_min.iter().map(|(k, v)| (k.to_string(), *v as f64)).collect::<std::collections::BTreeMap<_, _>>()));
        out.insert("ref_region_min_density_pooled".into(), serde_json::json!(region_pooled_min.iter().map(|(k, v)| (k.to_string(), *v as f64)).collect::<std::collections::BTreeMap<_, _>>()));
        out.insert("ref_density_ratio".into(), (rm.density_ratio as f64).into());
        // Per-region density legs (Owner ruling 2026-12-26):
        // face = min over face-region charts; body/garment =
        // min over body/skin charts in the same major-chart
        // class the coded leg used (area_world >= 0.02).
        out.insert("ref_face_region_min_density_region".into(), (face_min_region as f64).into());
        out.insert("ref_body_garment_min_density_region".into(), (body_garment_min_region as f64).into());
        out.insert("ref_density_ratio_region".into(), (rm.density_ratio_region as f64).into());
        out.insert("ref_mean_abs_log2".into(), (rm.mean_abs_log2 as f64).into());
        out.insert("ref_p95_abs_log2".into(), (rm.p95_abs_log2 as f64).into());
        out.insert("ref_flipped".into(), rm.flipped.into());
        out.insert("ref_overlaps".into(), rm.overlaps_outside_groups.into());
        out.insert("ref_occupancy".into(), (rm.occupancy as f64).into());
        out.insert("ref_occupancy_by_region".into(), serde_json::json!(rm.occupancy_by_region.iter().map(|(r, a)| serde_json::json!({"region": r, "occupancy": a})).collect::<Vec<_>>()));
        out.insert("ref_atlases".into(), rm.atlases.into());
        out.insert("ref_atlases_by_region".into(), serde_json::json!(rm.atlases_by_region.iter().map(|(r, k)| serde_json::json!({"region": r, "atlases": k})).collect::<Vec<_>>()));
        out.insert("ref_chart_count".into(), rm.charts.len().into());
    }

    println!("{}", serde_json::to_string_pretty(&serde_json::Value::Object(out)).unwrap());
}
