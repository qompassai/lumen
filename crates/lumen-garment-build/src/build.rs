//! BUILD orchestration (design §2): LOFT → TRANSFER →
//! CENSUS → REPORT, and the deterministic GLB writer. Gate
//! failures refuse with their GWB-* code; when measurements
//! exist at the point of failure they are placed in the
//! caller's report sink so the evidence is never lost.

use serde_json::{json, Map, Value};
use crate::mesh::glb::GlbDocument;
use crate::mesh::glb_build::BinSink;
use crate::mesh::transfer;

use crate::body::BodySurface;
use crate::canonical::{freeze_a, sha256_hex};
use crate::draft::{Draft, DraftPanel};
use crate::error::{GwbError, GwbResult};
use crate::inputs::{AnchorsDoc, BodyDoc, Constants, ResolvedDoc};

/// Hard bound for the station check: beyond this the body
/// GLB is simply the wrong body, whatever the re-derived
/// bar says (design §3.9 amendment, record §4).
pub const STATION_HARD_BAR_M: f64 = 0.050;

pub struct Thresholds {
    /// Station-check bar, re-derived from the measured
    /// residual distribution (record §4).
    pub station_bar_m: f64,
    pub note: String,
}

pub struct BuildOutput {
    pub glb_bytes: Vec<u8>,
    pub draft_doc: Value,
    pub draft_freeze: String,
    pub report_doc: Value,
    pub report_freeze: String,
}

struct PanelGeometry {
    /// Welded vertex indices per ring.
    rings: Vec<Vec<usize>>,
    /// Triangle indices grouped for this panel.
    indices: Vec<u32>,
}

/// Per-panel clearance split by ring closure kind.
#[derive(Clone)]
pub struct PanelClearance {
    pub gated_min: f64,
    pub gated_sum: f64,
    pub gated_count: usize,
    pub hull_min: f64,
    pub hull_sum: f64,
    pub hull_count: usize,
}

impl Default for PanelClearance {
    fn default() -> Self {
        PanelClearance {
            gated_min: f64::MAX,
            gated_sum: 0.0,
            gated_count: 0,
            hull_min: f64::MAX,
            hull_sum: 0.0,
            hull_count: 0,
        }
    }
}

impl PanelClearance {
    pub fn gated_mean(&self) -> f64 {
        self.gated_sum / self.gated_count.max(1) as f64
    }
    pub fn hull_mean(&self) -> f64 {
        self.hull_sum / self.hull_count.max(1) as f64
    }
}

/// Station residuals of a candidate body document against a
/// body surface, for the best-match margin test.
pub fn station_residuals(
    body: &BodySurface,
    doc: &BodyDoc,
) -> Vec<(String, f64, f64, f64)> {
    let mut out = Vec::new();
    if let Some(stations) = doc.loaded.value.get("station_z").and_then(Value::as_object) {
        for (station, z) in stations {
            let Some(doc_c) = doc.quantity(station) else {
                continue;
            };
            let Some(z) = z.as_f64() else { continue };
            let classes = station_classes(station);
            let segments = crate::body::plane_segments(
                body,
                &crate::body::Plane {
                    origin: [0.0, z, 0.0],
                    normal: [0.0, 1.0, 0.0],
                },
            );
            let chains = crate::body::section_chains(&segments, &classes);
            // Frame from the chains' centroid.
            let mut c = [0.0; 3];
            let mut n = 0usize;
            for ch in &chains {
                for p in &ch.points {
                    c[0] += p[0];
                    c[1] += p[1];
                    c[2] += p[2];
                    n += 1;
                }
            }
            if n == 0 {
                continue;
            }
            let frame = crate::body::RingFrame {
                centre: [c[0] / n as f64, z, c[2] / n as f64],
                u: [1.0, 0.0, 0.0],
                v: [0.0, 0.0, 1.0],
            };
            if let Some((loop2d, _)) = crate::body::assemble_loop(&chains, &frame) {
                let measured = crate::body::perimeter(&loop2d);
                out.push((
                    station.clone(),
                    doc_c,
                    measured,
                    (measured - doc_c).abs(),
                ));
            }
        }
    }
    out
}

fn station_classes(station: &str) -> Vec<usize> {
    use crate::body::{CLASS_ARM_L, CLASS_ARM_R, CLASS_LEG_L, CLASS_LEG_R, CLASS_TORSO};
    if station.contains("hip") {
        vec![CLASS_TORSO, CLASS_LEG_L, CLASS_LEG_R]
    } else if station.contains("thigh") {
        vec![CLASS_LEG_L, CLASS_LEG_R]
    } else if station.contains("upper_arm") {
        vec![CLASS_ARM_L, CLASS_ARM_R]
    } else {
        vec![CLASS_TORSO]
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build(
    resolved: &ResolvedDoc,
    body_doc: &BodyDoc,
    anchors: Option<&AnchorsDoc>,
    body: &BodySurface,
    constants: &Constants,
    thresholds: &Thresholds,
    draft_override: Option<Draft>,
    report_sink: &mut Option<Value>,
) -> GwbResult<BuildOutput> {
    // Identity check: the body document must be the body
    // the resolved document was resolved against.
    if body_doc.id != resolved.body_id || body_doc.loaded.freeze != resolved.body_freeze {
        return Err(GwbError::freeze(format!(
            "body document `{}` (freeze {}) does not match the resolved document's \
             body reference `{}` (freeze {})",
            body_doc.id, body_doc.loaded.freeze, resolved.body_id, resolved.body_freeze
        )));
    }
    // Station check gate (design §3.3/§3.9 as amended): the
    // body GLB's sections must match the body document.
    let draft = match draft_override {
        Some(d) => d,
        None => crate::draft::draft(resolved, body_doc, anchors, body, constants)?,
    };
    for check in &draft.station_checks {
        if check.fused {
            // Fused-silhouette station (a sleeve's arm on a
            // fused body): the measured arc + chord is not
            // the document's free-tube circumference; the
            // check is recorded in the fit report but does
            // not gate. Wrong-body discrimination rides on
            // the unfused stations and the candidate margin.
            continue;
        }
        let residual = (check.measured_m - check.doc_m).abs();
        if residual > thresholds.station_bar_m || residual > STATION_HARD_BAR_M {
            return Err(GwbError::new(
                "GWB-BODY-MISMATCH",
                format!(
                    "station check failed at `{}`: body document circumference {:.4} m vs \
                     body GLB section {:.4} m (residual {:.4} m over bar {:.4} m) — \
                     the GLB is not the document's body",
                    check.station, check.doc_m, check.measured_m, residual,
                    thresholds.station_bar_m
                ),
            ));
        }
    }

    let draft_doc = draft.to_doc(
        resolved,
        body_doc,
        &body.file_sha256,
        anchors.map(|a| a.loaded.freeze.as_str()),
        constants,
    );
    let draft_freeze = freeze_a(&draft_doc);

    // ---- LOFT ----
    let grid = constants.glb_weld_grid_m;
    let mut verts: Vec<[f32; 3]> = Vec::new();
    let mut vert_home: Vec<(usize, usize)> = Vec::new(); // (panel, ring)
    let mut weld: std::collections::HashMap<(i64, i64, i64), usize> =
        std::collections::HashMap::new();
    let mut panel_geoms: Vec<PanelGeometry> = Vec::new();
    for (pi, panel) in draft.panels.iter().enumerate() {
        let mut rings_idx: Vec<Vec<usize>> = Vec::new();
        for (ri, ring) in panel.rings.iter().enumerate() {
            let mut row = Vec::with_capacity(ring.points.len());
            for p in &ring.points {
                let f = [p[0] as f32, p[1] as f32, p[2] as f32];
                let key = (
                    (f[0] as f64 / grid).round() as i64,
                    (f[1] as f64 / grid).round() as i64,
                    (f[2] as f64 / grid).round() as i64,
                );
                let idx = *weld.entry(key).or_insert_with(|| {
                    verts.push(f);
                    vert_home.push((pi, ri));
                    verts.len() - 1
                });
                row.push(idx);
            }
            rings_idx.push(row);
        }
        let mut indices: Vec<u32> = Vec::new();
        for k in 0..panel.rings.len().saturating_sub(1) {
            let count = panel.rings[k].points.len();
            let top_i = if panel.kind == "wrap" { count } else { count - 1 };
            for i in 0..top_i {
                let i2 = if panel.kind == "wrap" {
                    (i + 1) % count
                } else {
                    i + 1
                };
                let a = rings_idx[k][i] as u32;
                let b = rings_idx[k][i2] as u32;
                let c = rings_idx[k + 1][i2] as u32;
                let d = rings_idx[k + 1][i] as u32;
                indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        }
        panel_geoms.push(PanelGeometry {
            rings: rings_idx,
            indices,
        });
    }
    // ---- CONFORM (L-201 cure): signed volumetric fit ----
    let conform = conform_to_body(&mut verts, &panel_geoms, body);
    eprintln!(
        "garment-build: CONFORM displaced {} verts, max {:.4} m, {} passes, residual signed min {:.4} m",
        conform.displaced, conform.max_displacement_m, conform.passes, conform.residual_min_m
    );

    // Normals (area-weighted), then per-panel outward flip.
    let mut normals = compute_normals(&verts, &panel_geoms);
    for (pi, panel) in draft.panels.iter().enumerate() {
        let mut dot_sum = 0.0f64;
        for (ri, ring) in panel.rings.iter().enumerate() {
            for (vi, &idx) in panel_geoms[pi].rings[ri].iter().enumerate() {
                let p = panel.rings[ri].points[vi];
                let radial = crate::body::sub(p, ring.frame.centre);
                let n = normals[idx];
                dot_sum += (n[0] as f64) * radial[0]
                    + (n[1] as f64) * radial[1]
                    + (n[2] as f64) * radial[2];
            }
        }
        if dot_sum < 0.0 {
            for tri in panel_geoms[pi].indices.chunks_exact_mut(3) {
                tri.swap(1, 2);
            }
        }
    }
    normals = compute_normals(&verts, &panel_geoms);
    // Zero normals (degenerate neighbourhoods) fall back to
    // the radial direction of their home ring.
    for (idx, n) in normals.iter_mut().enumerate() {
        if n.iter().all(|v| *v == 0.0) {
            let (pi, ri) = vert_home[idx];
            let c = draft.panels[pi].rings[ri].frame.centre;
            let p = verts[idx];
            let r = crate::body::normalize([
                p[0] as f64 - c[0],
                p[1] as f64 - c[1],
                p[2] as f64 - c[2],
            ]);
            *n = [r[0] as f32, r[1] as f32, r[2] as f32];
        }
    }

    // ---- TRANSFER (meshfit S3, Wrap W-5) ----
    let base = body.as_primitive();
    let target = crate::mesh::geom::PrimitiveData {
        positions: verts.clone(),
        normals: None,
        uvs: None,
        indices: Vec::new(),
        joints: None,
        weights: None,
        morph_names: Vec::new(),
        morph_positions: Vec::new(),
    };
    let base_hash = crate::mesh::hash::geometry_hash(&base.positions, &base.indices);
    let correspondence = transfer::build_correspondence(&base, &target, &base_hash)
        .map_err(|e| GwbError::new("GWB-FIT", format!("correspondence: {e}")))?;
    let transferred = transfer::transfer_weights(&base, &correspondence)
        .map_err(|e| GwbError::new("GWB-FIT", format!("weight transfer: {e}")))?;
    // Sampled-multiset masses: the denominator the garment
    // can honestly be judged against (record §4).
    let joint_count = body.joint_names.len();
    let mut sampled_mass = vec![0.0f64; joint_count];
    let mut garment_mass = vec![0.0f64; joint_count];
    for (vi, &src) in correspondence.nearest_base_vertex.iter().enumerate() {
        let brow = base.weights.as_ref().unwrap()[src as usize];
        let bjoint = base.joints.as_ref().unwrap()[src as usize];
        for k in 0..4 {
            sampled_mass[bjoint[k] as usize] += brow[k] as f64;
            garment_mass[transferred.joints[vi][k] as usize] +=
                transferred.weights[vi][k] as f64;
        }
    }
    let mut max_delta_ratio = 0.0f64;
    let mut worst_joint = String::new();
    for j in 0..joint_count {
        if sampled_mass[j] > 0.0 {
            let ratio = (garment_mass[j] - sampled_mass[j]).abs() / sampled_mass[j];
            if ratio > max_delta_ratio {
                max_delta_ratio = ratio;
                worst_joint = body.joint_names[j].clone();
            }
        }
    }
    if max_delta_ratio > 0.05 {
        return Err(GwbError::new(
            "GWB-FIT",
            format!(
                "weight transfer: joint `{worst_joint}` loses {:.2}% of its sampled weight \
                 mass (bar 5%)",
                max_delta_ratio * 100.0
            ),
        ));
    }
    for (vi, row) in transferred.weights.iter().enumerate() {
        let sum: f32 = row.iter().sum();
        if (sum - 1.0).abs() > 1e-3 {
            return Err(GwbError::new(
                "GWB-FIT",
                format!("weight transfer: vertex {vi} weights sum to {sum}, not 1"),
            ));
        }
    }

    // ---- Seam gaps on the lofted mesh ----
    let mut seam_measurements: Vec<(String, String, String, String, f64)> = Vec::new();
    for pair in &draft.sewing {
        let pa = draft
            .panels
            .iter()
            .position(|p| p.name == pair.a_panel)
            .unwrap();
        let pb = draft
            .panels
            .iter()
            .position(|p| p.name == pair.b_panel)
            .unwrap();
        let ea = edge_points(&panel_geoms[pa], &draft.panels[pa], pair.a_edge, &verts);
        let eb = edge_points(&panel_geoms[pb], &draft.panels[pb], pair.b_edge, &verts);
        let gap = nearest_gap(&ea, &eb);
        seam_measurements.push((
            pair.a_panel.clone(),
            pair.a_edge.to_string(),
            pair.b_panel.clone(),
            pair.b_edge.to_string(),
            gap,
        ));
        if gap > constants.seam_gap_bar_m {
            return Err(GwbError::new(
                "GWB-SEAM-GAP",
                format!(
                    "sewn-required edge {}:{} to {}:{} misses by {:.4} m (bar {:.4} m)",
                    pair.a_panel, pair.a_edge, pair.b_panel, pair.b_edge, gap,
                    constants.seam_gap_bar_m
                ),
            ));
        }
    }

    // ---- Clearance against the body surface ----
    // Gated stats cover vertices on surface-true rings
    // (single / chord / hull-contained closures). Vertices on
    // hull-bridged rings are reported separately: the bridge
    // is a declared silhouette approximation and its clearance
    // profile is a property of the approximation, not of the
    // fit (record §4 amendment).
    let clearance = measure_clearance(&verts, body);
    let mut panel_clearance: Vec<PanelClearance> = Vec::new();
    for (pi, panel) in draft.panels.iter().enumerate() {
        let mut pc = PanelClearance::default();
        for (idx, home) in vert_home.iter().enumerate() {
            if home.0 != pi {
                continue;
            }
            let d = clearance[idx];
            // Gated bucket: surface-true rings only (Single,
            // HullContained). Hull rings bridge between
            // regions and Chord rings contain construction
            // chords through the body; both are reported in
            // the second bucket, not gated.
            if matches!(
                panel.rings[home.1].closure,
                crate::body::Closure::Hull | crate::body::Closure::Chord
            ) {
                pc.hull_min = pc.hull_min.min(d);
                pc.hull_sum += d;
                pc.hull_count += 1;
            } else {
                pc.gated_min = pc.gated_min.min(d);
                pc.gated_sum += d;
                pc.gated_count += 1;
            }
        }
        panel_clearance.push(pc);
    }

    // ---- GLB assembly ----
    let materials = distinct_styles(&draft.panels);
    let glb = assemble_glb(
        body,
        &draft,
        &panel_geoms,
        &materials,
        &verts,
        &normals,
        &transferred.joints,
        &transferred.weights,
        &draft_freeze,
        resolved,
        body_doc,
        constants,
        None, // report freeze filled below via placeholder pass
    )?;

    // ---- CENSUS of the assembled GLB ----
    let census = census_glb(&glb, body)?;
    let tri_count: usize = panel_geoms.iter().map(|g| g.indices.len() / 3).sum();

    // ---- REPORT ----
    let report = make_report(
        resolved,
        body_doc,
        anchors,
        body,
        constants,
        thresholds,
        &draft,
        &draft_freeze,
        &panel_clearance,
        &seam_measurements,
        max_delta_ratio,
        &census,
        verts.len(),
        tri_count,
    );
    let report_freeze = freeze_a(&report);
    *report_sink = Some(report.clone());

    // Re-assemble with the report freeze embedded (census
    // counts do not depend on extras, so the census stands).
    let glb = assemble_glb(
        body,
        &draft,
        &panel_geoms,
        &materials,
        &verts,
        &normals,
        &transferred.joints,
        &transferred.weights,
        &draft_freeze,
        resolved,
        body_doc,
        constants,
        Some(&report_freeze),
    )?;
    let census2 = census_glb(&glb, body)?;
    if census2 != census {
        return Err(GwbError::new(
            "GWB-CENSUS",
            "output census changed when the report freeze was embedded".into(),
        ));
    }

    // Clearance gate (L-201 cure): the SIGNED full-surface
    // measurement gates EVERY panel on its worst vertex,
    // over all rings. Compressive drafting (a wrap panel
    // drafted under the station circumference) and
    // hull/chord ring closures are section-plane
    // properties; neither licenses a vertex sitting inside
    // the body volume, which is what the pre-cure gate's
    // compressive exemption and surface-true-only bucket
    // allowed Prima's blouse to do. The legacy mean band
    // still applies to the surface-true bucket of
    // non-compressive panels.
    for (pi, panel) in draft.panels.iter().enumerate() {
        let pc = &panel_clearance[pi];
        let mut all_min = f64::MAX;
        if pc.gated_count > 0 {
            all_min = all_min.min(pc.gated_min);
        }
        if pc.hull_count > 0 {
            all_min = all_min.min(pc.hull_min);
        }
        if all_min < 0.0005 {
            return Err(GwbError::new(
                "GWB-FIT",
                format!(
                    "clearance gate: panel `{}` signed min {:.4} m over all rings \
                     (bar >= 0.0005 m) — volumetric penetration or sub-bar clearance",
                    panel.name, all_min
                ),
            ));
        }
        let compressive = panel.kind == "wrap"
            && body_doc
                .quantity(&panel.station)
                .map(|c| panel.target_m < c * 0.999)
                .unwrap_or(false);
        if compressive || pc.gated_count == 0 {
            continue;
        }
        let (min, mean) = (pc.gated_min, pc.gated_mean());
        if min < 0.0005 || !(0.001..=0.010).contains(&mean) {
            return Err(GwbError::new(
                "GWB-FIT",
                format!(
                    "clearance gate: panel `{}` min {:.4} m / mean {:.4} m outside \
                     min >= 0.0005, mean in [0.001, 0.010]",
                    panel.name, min, mean
                ),
            ));
        }
    }

    Ok(BuildOutput {
        glb_bytes: glb,
        draft_doc,
        draft_freeze,
        report_doc: report,
        report_freeze,
    })
}

fn compute_normals(verts: &[[f32; 3]], geoms: &[PanelGeometry]) -> Vec<[f32; 3]> {
    let mut normals = vec![[0.0f32; 3]; verts.len()];
    for geom in geoms {
        for tri in geom.indices.chunks_exact(3) {
            let (a, b, c) = (
                verts[tri[0] as usize],
                verts[tri[1] as usize],
                verts[tri[2] as usize],
            );
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let n = [
                u[1] * v[2] - u[2] * v[1],
                u[2] * v[0] - u[0] * v[2],
                u[0] * v[1] - u[1] * v[0],
            ];
            for &idx in tri {
                let e = &mut normals[idx as usize];
                e[0] += n[0];
                e[1] += n[1];
                e[2] += n[2];
            }
        }
    }
    for n in normals.iter_mut() {
        let l = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if l > 0.0 {
            n[0] /= l;
            n[1] /= l;
            n[2] /= l;
        }
    }
    normals
}

fn edge_points(
    geom: &PanelGeometry,
    panel: &DraftPanel,
    edge: &str,
    verts: &[[f32; 3]],
) -> Vec<[f64; 3]> {
    let ring = if edge == "top" {
        &geom.rings[0]
    } else {
        geom.rings.last().unwrap()
    };
    let _ = panel;
    ring.iter()
        .map(|&i| {
            let p = verts[i];
            [p[0] as f64, p[1] as f64, p[2] as f64]
        })
        .collect()
}

fn nearest_gap(a: &[[f64; 3]], b: &[[f64; 3]]) -> f64 {
    let mut max_gap = 0.0f64;
    for p in a {
        let mut best = f64::MAX;
        for q in b {
            let d = (p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2);
            if d < best {
                best = d;
            }
        }
        let d = best.sqrt();
        if d > max_gap {
            max_gap = d;
        }
    }
    max_gap
}

/// One vertex's signed clearance sample: the signed
/// distance to the closest body triangle (negative INSIDE
/// the body surface — the sign is the closest triangle's
/// outward normal applied to the point), the closest point
/// on that triangle, and the triangle's unit normal.
pub struct ClearanceSample {
    pub signed_m: f64,
    pub closest: [f64; 3],
    pub normal: [f64; 3],
}

/// Signed point-to-body-surface distances for every garment
/// vertex, via a uniform grid over body triangles
/// (deterministic: candidates are reduced by (distance,
/// triangle index)). This replaces the unsigned measurement
/// whose sign-blindness certified Prima's blouse at +1.85 mm
/// while 85 of its vertices sat inside the torso (L-201):
/// the signed form is the volumetric truth the census
/// measures, and it gates every panel (see the clearance
/// gate in `build`).
fn measure_signed_clearance(verts: &[[f32; 3]], body: &BodySurface) -> Vec<ClearanceSample> {
    let cell = 0.05f64;
    let key = |p: [f64; 3]| -> (i64, i64, i64) {
        (
            (p[0] / cell).floor() as i64,
            (p[1] / cell).floor() as i64,
            (p[2] / cell).floor() as i64,
        )
    };
    let mut grid: std::collections::HashMap<(i64, i64, i64), Vec<u32>> =
        std::collections::HashMap::new();
    let mut large: Vec<u32> = Vec::new();
    for (ti, tri) in body.indices.chunks_exact(3).enumerate() {
        let mut lo = [f64::MAX; 3];
        let mut hi = [f64::MIN; 3];
        for &vi in tri {
            let p = body.positions[vi as usize];
            for a in 0..3 {
                lo[a] = lo[a].min(p[a] as f64);
                hi[a] = hi[a].max(p[a] as f64);
            }
        }
        let klo = key(lo);
        let khi = key(hi);
        if khi.0 - klo.0 > 8 || khi.1 - klo.1 > 8 || khi.2 - klo.2 > 8 {
            large.push(ti as u32);
            continue;
        }
        for x in klo.0..=khi.0 {
            for y in klo.1..=khi.1 {
                for z in klo.2..=khi.2 {
                    grid.entry((x, y, z)).or_default().push(ti as u32);
                }
            }
        }
    }
    let tri_pts = |ti: u32| -> [[f64; 3]; 3] {
        let tri = &body.indices[(ti as usize) * 3..(ti as usize) * 3 + 3];
        tri.iter()
            .map(|&vi| {
                let p = body.positions[vi as usize];
                [p[0] as f64, p[1] as f64, p[2] as f64]
            })
            .collect::<Vec<_>>()
            .try_into()
            .unwrap()
    };
    verts
        .iter()
        .map(|v| {
            let p = [v[0] as f64, v[1] as f64, v[2] as f64];
            let c = key(p);
            let mut best = (f64::MAX, u32::MAX, p);
            let mut consider = |ti: u32, best: &mut (f64, u32, [f64; 3])| {
                let (q, d) = point_triangle_closest(p, tri_pts(ti));
                if (d, ti) < (best.0, best.1) {
                    *best = (d, ti, q);
                }
            };
            for &ti in &large {
                consider(ti, &mut best);
            }
            let mut radius = 0i64;
            loop {
                for x in (c.0 - radius)..=(c.0 + radius) {
                    for y in (c.1 - radius)..=(c.1 + radius) {
                        for z in (c.2 - radius)..=(c.2 + radius) {
                            if radius > 0
                                && (x - c.0).abs() != radius
                                && (y - c.1).abs() != radius
                                && (z - c.2).abs() != radius
                            {
                                continue;
                            }
                            if let Some(list) = grid.get(&(x, y, z)) {
                                for &ti in list {
                                    consider(ti, &mut best);
                                }
                            }
                        }
                    }
                }
                if best.0 <= radius as f64 * cell || radius > 6 {
                    break;
                }
                radius += 1;
            }
            let (dist, ti, q) = best;
            if ti == u32::MAX {
                return ClearanceSample {
                    signed_m: dist,
                    closest: q,
                    normal: [0.0, 0.0, 0.0],
                };
            }
            let t = tri_pts(ti);
            let u = crate::body::sub(t[1], t[0]);
            let w = crate::body::sub(t[2], t[0]);
            let n = [
                u[1] * w[2] - u[2] * w[1],
                u[2] * w[0] - u[0] * w[2],
                u[0] * w[1] - u[1] * w[0],
            ];
            let len = crate::body::dot(n, n).sqrt();
            let normal = if len > 0.0 {
                [n[0] / len, n[1] / len, n[2] / len]
            } else {
                [0.0, 0.0, 0.0]
            };
            let side = crate::body::dot(crate::body::sub(p, q), normal);
            ClearanceSample {
                signed_m: if side < 0.0 { -dist } else { dist },
                closest: q,
                normal,
            }
        })
        .collect()
}

/// Signed clearance per garment vertex (metres; negative =
/// inside the body). Kept under the historical name: every
/// consumer of the old unsigned values (panel buckets, the
/// fit report) now reads the signed truth, which agrees
/// with the unsigned value wherever the vertex is outside.
fn measure_clearance(verts: &[[f32; 3]], body: &BodySurface) -> Vec<f64> {
    measure_signed_clearance(verts, body)
        .iter()
        .map(|s| s.signed_m)
        .collect()
}

/// Closest point on a triangle to a point, and the distance
/// (Ericson's closest-point-on-triangle, region cases in
/// fixed order — the region logic of the former
/// point_triangle_distance, returning the point itself).
fn point_triangle_closest(p: [f64; 3], t: [[f64; 3]; 3]) -> ([f64; 3], f64) {
    let (a, b, c) = (t[0], t[1], t[2]);
    let ab = crate::body::sub(b, a);
    let ac = crate::body::sub(c, a);
    let ap = crate::body::sub(p, a);
    let dist = |q: [f64; 3]| crate::body::dot(crate::body::sub(p, q), crate::body::sub(p, q)).sqrt();
    let d1 = crate::body::dot(ab, ap);
    let d2 = crate::body::dot(ac, ap);
    if d1 <= 0.0 && d2 <= 0.0 {
        return (a, dist(a));
    }
    let bp = crate::body::sub(p, b);
    let d3 = crate::body::dot(ab, bp);
    let d4 = crate::body::dot(ac, bp);
    if d3 >= 0.0 && d4 <= d3 {
        return (b, dist(b));
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        let v = d1 / (d1 - d3);
        let q = [a[0] + ab[0] * v, a[1] + ab[1] * v, a[2] + ab[2] * v];
        return (q, dist(q));
    }
    let cp = crate::body::sub(p, c);
    let d5 = crate::body::dot(ab, cp);
    let d6 = crate::body::dot(ac, cp);
    if d6 >= 0.0 && d5 <= d6 {
        return (c, dist(c));
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        let w = d2 / (d2 - d6);
        let q = [a[0] + ac[0] * w, a[1] + ac[1] * w, a[2] + ac[2] * w];
        return (q, dist(q));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && (d4 - d3) >= 0.0 && (d5 - d6) >= 0.0 {
        let w = (d4 - d3) / ((d4 - d3) + (d5 - d6));
        let q = [
            b[0] + (c[0] - b[0]) * w,
            b[1] + (c[1] - b[1]) * w,
            b[2] + (c[2] - b[2]) * w,
        ];
        return (q, dist(q));
    }
    let denom = 1.0 / (va + vb + vc);
    let v = vb * denom;
    let w = vc * denom;
    let q = [
        a[0] + ab[0] * v + ac[0] * w,
        a[1] + ab[1] * v + ac[1] * w,
        a[2] + ab[2] * v + ac[2] * w,
    ];
    (q, dist(q))
}

/// The signed clearance every garment vertex must reach
/// under CONFORM (metres).
pub const CONFORM_TARGET_M: f64 = 0.001;
/// A tapered neighbour is never pushed past this signed
/// clearance (metres).
const CONFORM_TAPER_CAP_M: f64 = 0.003;
const CONFORM_MAX_PASSES: usize = 6;

/// What CONFORM did, for the build log and the record.
pub struct ConformStats {
    pub displaced: usize,
    pub max_displacement_m: f64,
    pub passes: usize,
    pub residual_min_m: f64,
}

/// CONFORM stage (the L-201 cure's second half): displace
/// every vertex whose signed clearance is below
/// CONFORM_TARGET_M outward along its closest body
/// triangle's normal until it stands at the target, with a
/// one-ring neighbour taper (half strength, capped) so the
/// displacement field has no cliff edge. Iterated: each
/// pass re-measures the signed field, so curvature error
/// converges instead of being assumed away. Deterministic:
/// adjacency is sorted/deduped and every reduction is by
/// fixed index order. Vertices at or above the target are
/// never moved by their own deficit — only the capped
/// taper can touch a vertex below the cap.
fn conform_to_body(
    verts: &mut Vec<[f32; 3]>,
    geoms: &[PanelGeometry],
    body: &BodySurface,
) -> ConformStats {
    let mut adj: Vec<Vec<u32>> = vec![Vec::new(); verts.len()];
    for g in geoms {
        for tri in g.indices.chunks_exact(3) {
            for (a, b) in [(0usize, 1usize), (1, 2), (2, 0)] {
                adj[tri[a] as usize].push(tri[b]);
                adj[tri[b] as usize].push(tri[a]);
            }
        }
    }
    for a in adj.iter_mut() {
        a.sort_unstable();
        a.dedup();
    }
    let orig = verts.clone();
    let mut passes = 0usize;
    for pass in 0..CONFORM_MAX_PASSES {
        let samples = measure_signed_clearance(verts, body);
        let deficit: Vec<f64> = samples
            .iter()
            .map(|s| (CONFORM_TARGET_M - s.signed_m).max(0.0))
            .collect();
        if deficit.iter().all(|&d| d == 0.0) {
            break;
        }
        // Neighbour taper: one ring at half the source
        // deficit, capped so a bystander vertex is never
        // pushed past CONFORM_TAPER_CAP_M of clearance.
        let mut disp = deficit.clone();
        for (i, &d) in deficit.iter().enumerate() {
            if d > 0.0 {
                for &j in &adj[i] {
                    let j = j as usize;
                    if deficit[j] == 0.0 {
                        let cand = (0.5 * d).min((CONFORM_TAPER_CAP_M - samples[j].signed_m).max(0.0));
                        if cand > disp[j] {
                            disp[j] = cand;
                        }
                    }
                }
            }
        }
        for i in 0..verts.len() {
            if disp[i] > 0.0 {
                let n = samples[i].normal;
                verts[i] = [
                    (verts[i][0] as f64 + n[0] * disp[i]) as f32,
                    (verts[i][1] as f64 + n[1] * disp[i]) as f32,
                    (verts[i][2] as f64 + n[2] * disp[i]) as f32,
                ];
            }
        }
        passes = pass + 1;
    }
    let samples = measure_signed_clearance(verts, body);
    let residual_min_m = samples
        .iter()
        .map(|s| s.signed_m)
        .fold(f64::MAX, f64::min);
    let mut displaced = 0usize;
    let mut max_displacement_m = 0.0f64;
    for i in 0..verts.len() {
        let d = crate::body::dot(
            crate::body::sub(
                [verts[i][0] as f64, verts[i][1] as f64, verts[i][2] as f64],
                [orig[i][0] as f64, orig[i][1] as f64, orig[i][2] as f64],
            ),
            crate::body::sub(
                [verts[i][0] as f64, verts[i][1] as f64, verts[i][2] as f64],
                [orig[i][0] as f64, orig[i][1] as f64, orig[i][2] as f64],
            ),
        )
        .sqrt();
        if d > 0.0 {
            displaced += 1;
            if d > max_displacement_m {
                max_displacement_m = d;
            }
        }
    }
    ConformStats {
        displaced,
        max_displacement_m,
        passes,
        residual_min_m,
    }
}


fn distinct_styles(panels: &[DraftPanel]) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for p in panels {
        if !out.contains(&p.style) {
            out.push(p.style.clone());
        }
    }
    out
}

#[derive(PartialEq, Debug)]
struct CensusOut {
    meshes: usize,
    primitives: usize,
    morph_targets: usize,
    joints: usize,
    vertices: usize,
    weighted: bool,
}

fn census_glb(bytes: &[u8], body: &BodySurface) -> GwbResult<CensusOut> {
    let doc = GlbDocument::parse(bytes)
        .map_err(|e| GwbError::new("GWB-CENSUS", format!("output GLB parse: {e}")))?;
    let meshes = doc
        .json
        .get("meshes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if meshes.len() != 1 {
        return Err(GwbError::new(
            "GWB-CENSUS",
            format!("output must carry exactly one mesh; found {}", meshes.len()),
        ));
    }
    let prims = meshes[0]
        .get("primitives")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut morphs = 0usize;
    for prim in &prims {
        if let Some(t) = prim.get("targets").and_then(Value::as_array) {
            morphs += t.len();
        }
    }
    if morphs != 0 {
        return Err(GwbError::new(
            "GWB-CENSUS",
            format!("output carries {morphs} morph targets; v1 garments carry none"),
        ));
    }
    let skins = doc
        .json
        .get("skins")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if skins.len() != 1 {
        return Err(GwbError::new(
            "GWB-CENSUS",
            format!("output must carry exactly one skin; found {}", skins.len()),
        ));
    }
    let nodes = doc
        .json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let joint_names: Vec<String> = skins[0]
        .get("joints")
        .and_then(Value::as_array)
        .map(|js| {
            js.iter()
                .map(|j| {
                    nodes[j.as_u64().unwrap_or(0) as usize]
                        .get("name")
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                })
                .collect()
        })
        .unwrap_or_default();
    if joint_names != body.joint_names {
        return Err(GwbError::new(
            "GWB-CENSUS",
            "output skin joint set differs from the body input's skeleton".into(),
        ));
    }
    // Every vertex weighted.
    let weights_idx = prims[0]["attributes"]["WEIGHTS_0"]
        .as_u64()
        .ok_or_else(|| GwbError::new("GWB-CENSUS", "output lacks WEIGHTS_0".into()))?
        as usize;
    let weights = doc
        .accessor_f32(weights_idx)
        .map_err(|e| GwbError::new("GWB-CENSUS", format!("weights read: {e}")))?;
    let mut weighted = true;
    for row in weights.chunks_exact(4) {
        let sum: f32 = row.iter().sum();
        if (sum - 1.0).abs() > 1e-3 {
            weighted = false;
        }
    }
    if !weighted {
        return Err(GwbError::new(
            "GWB-CENSUS",
            "output carries vertices whose weights do not sum to 1".into(),
        ));
    }
    let pos_idx = prims[0]["attributes"]["POSITION"]
        .as_u64()
        .unwrap_or(0) as usize;
    let vertices = doc
        .accessor_count(pos_idx)
        .map_err(|e| GwbError::new("GWB-CENSUS", format!("position count: {e}")))?;
    Ok(CensusOut {
        meshes: 1,
        primitives: prims.len(),
        morph_targets: morphs,
        joints: joint_names.len(),
        vertices,
        weighted,
    })
}

#[allow(clippy::too_many_arguments)]
fn assemble_glb(
    body: &BodySurface,
    draft: &Draft,
    panel_geoms: &[PanelGeometry],
    materials: &[String],
    verts: &[[f32; 3]],
    normals: &[[f32; 3]],
    joints: &[[u16; 4]],
    weights: &[[f32; 4]],
    draft_freeze: &str,
    resolved: &ResolvedDoc,
    body_doc: &BodyDoc,
    constants: &Constants,
    report_freeze: Option<&str>,
) -> GwbResult<Vec<u8>> {
    let mut sink = BinSink::new();
    let acc_pos = sink.accessor_vec3(verts);
    let acc_nor = sink.accessor_vec3(normals);
    let acc_joints = sink.accessor_vec4_u16(joints);
    let acc_weights = sink.accessor_vec4_f32(weights);
    let mut acc_indices: Vec<usize> = Vec::new();
    for (mi, _) in materials.iter().enumerate() {
        let mut idx: Vec<u32> = Vec::new();
        for (pi, panel) in draft.panels.iter().enumerate() {
            if panel.style == materials[mi] {
                idx.extend_from_slice(&panel_geoms[pi].indices);
            }
        }
        acc_indices.push(sink.accessor_indices(&idx));
    }
    let acc_ibm = sink.accessor_mat4(&body.inverse_bind_matrices);
    let buffer_views = sink.buffer_views().to_vec();
    let accessors = sink.accessors().to_vec();
    let bin = sink.bin().to_vec();

    // Nodes: the body GLB's nodes verbatim minus mesh/skin,
    // plus the garment node appended.
    let src_nodes = body
        .glb_json
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut nodes: Vec<Value> = src_nodes
        .iter()
        .map(|n| {
            let mut m = n.as_object().cloned().unwrap_or_default();
            m.remove("mesh");
            m.remove("skin");
            m.remove("camera");
            Value::Object(m)
        })
        .collect();
    let garment_node = nodes.len();
    nodes.push(json!({
        "name": format!("{}-garment", resolved.template_id),
        "mesh": 0,
        "skin": 0,
    }));
    let mut scenes = body
        .glb_json
        .get("scenes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    if scenes.is_empty() {
        scenes.push(json!({"nodes": []}));
    }
    if let Some(scene_nodes) = scenes[0].get_mut("nodes").and_then(Value::as_array_mut) {
        scene_nodes.push(Value::from(garment_node as u64));
    }
    let src_skin = body
        .glb_json
        .get("skins")
        .and_then(Value::as_array)
        .and_then(|s| s.first().cloned())
        .unwrap_or_else(|| json!({}));
    let mut skin_obj = Map::new();
    skin_obj.insert(
        "joints".into(),
        src_skin.get("joints").cloned().unwrap_or(json!([])),
    );
    skin_obj.insert("inverseBindMatrices".into(), Value::from(acc_ibm as u64));
    if let Some(skel) = src_skin.get("skeleton") {
        skin_obj.insert("skeleton".into(), skel.clone());
    }
    if let Some(name) = src_skin.get("name") {
        skin_obj.insert("name".into(), name.clone());
    }
    let primitives: Vec<Value> = materials
        .iter()
        .enumerate()
        .map(|(mi, _)| {
            json!({
                "attributes": {
                    "POSITION": acc_pos,
                    "NORMAL": acc_nor,
                    "JOINTS_0": acc_joints,
                    "WEIGHTS_0": acc_weights,
                },
                "indices": acc_indices[mi],
                "material": mi,
            })
        })
        .collect();
    let mut extras = Map::new();
    extras.insert("draft_freeze".into(), json!(draft_freeze));
    extras.insert("resolved_freeze".into(), json!(resolved.loaded.freeze));
    extras.insert("body_freeze".into(), json!(body_doc.loaded.freeze));
    extras.insert("constants_freeze".into(), json!(constants.freeze));
    if let Some(rf) = report_freeze {
        extras.insert("fit_report_freeze".into(), json!(rf));
    }
    let doc = json!({
        // T-G6: the generator string names the shared builder format + version;
        // both implementations emit it verbatim (see lib.rs note).
        "asset": {"version": "2.0", "generator": "torogao-garment-build/0.1.0"},
        "scene": 0,
        "scenes": scenes,
        "nodes": nodes,
        "meshes": [{
            "name": format!("{}-garment", resolved.template_id),
            "primitives": primitives,
            "extras": {"targetNames": []},
        }],
        "materials": materials.iter().map(|style| json!({
            "name": style,
            "doubleSided": true,
            "pbrMetallicRoughness": {"metallicFactor": 0.0, "roughnessFactor": 1.0},
        })).collect::<Vec<_>>(),
        "skins": [Value::Object(skin_obj)],
        "accessors": accessors,
        "bufferViews": buffer_views,
        "buffers": [{"byteLength": bin.len()}],
        "extras": {"garment-build": Value::Object(extras)},
    });
    let doc = sort_keys(&doc);
    let json_bytes = serde_json::to_vec(&doc)
        .map_err(|e| GwbError::field(format!("GLB json: {e}")))?;
    let json_pad = (4 - json_bytes.len() % 4) % 4;
    let bin_pad = (4 - bin.len() % 4) % 4;
    let total = 12 + 8 + json_bytes.len() + json_pad + 8 + bin.len() + bin_pad;
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&((json_bytes.len() + json_pad) as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend(std::iter::repeat(b' ').take(json_pad));
    out.extend_from_slice(&((bin.len() + bin_pad) as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out.extend(std::iter::repeat(0u8).take(bin_pad));
    Ok(out)
}

fn sort_keys(value: &Value) -> Value {
    match value {
        Value::Object(map) => {
            let sorted: Map<String, Value> = map
                .iter()
                .collect::<std::collections::BTreeMap<_, _>>()
                .into_iter()
                .map(|(k, v)| (k.clone(), sort_keys(v)))
                .collect();
            Value::Object(sorted)
        }
        Value::Array(items) => Value::Array(items.iter().map(sort_keys).collect()),
        other => other.clone(),
    }
}

#[allow(clippy::too_many_arguments)]
fn make_report(
    resolved: &ResolvedDoc,
    body_doc: &BodyDoc,
    anchors: Option<&AnchorsDoc>,
    body: &BodySurface,
    constants: &Constants,
    thresholds: &Thresholds,
    draft: &Draft,
    draft_freeze: &str,
    panel_clearance: &[PanelClearance],
    seam_measurements: &[(String, String, String, String, f64)],
    max_delta_ratio: f64,
    census: &CensusOut,
    vertex_count: usize,
    tri_count: usize,
) -> Value {
    let canonical: Vec<String> = crate::mesh::skeleton::CANONICAL_JOINTS
        .iter()
        .map(|(name, _)| name.to_string())
        .collect();
    let body_short: Vec<String> = body
        .joint_names
        .iter()
        .map(|n| n.rsplit(':').next().unwrap_or(n).to_string())
        .collect();
    let delta: Vec<String> = canonical
        .iter()
        .filter(|j| !body_short.contains(j))
        .cloned()
        .collect();
    let extra: Vec<String> = body_short
        .iter()
        .filter(|j| !canonical.contains(j))
        .cloned()
        .collect();
    json!({
        "format": "garment-fit-report/1",
        "version": 1,
        // T-G6: shared builder-format identity string (see lib.rs note).
        "builder": "torogao-garment-build 0.1.0",
        "inputs": {
            "resolved": {"id": resolved.template_id, "freeze": resolved.loaded.freeze, "dialect": resolved.loaded.dialect},
            "body": {"id": body_doc.id, "freeze": body_doc.loaded.freeze, "dialect": body_doc.loaded.dialect},
            "body_glb_sha256": body.file_sha256,
            "anchors": anchors.map(|a| json!({"freeze": a.loaded.freeze, "dialect": a.loaded.dialect})),
            "constants_freeze": constants.freeze,
            "draft_freeze": draft_freeze,
        },
        "skeleton": {
            "class": if delta.is_empty() && extra.is_empty() { "canonical-65" } else { "body-input" },
            "joints": body.joint_names.len(),
            "missing_vs_canonical": delta,
            "extra_vs_canonical": extra,
        },
        "station_checks": draft.station_checks.iter().map(|s| json!({
            "station": s.station,
            "doc_m": s.doc_m,
            "measured_m": s.measured_m,
            "measured_at_z": s.measured_at_z,
            "fused": s.fused,
            "residual_m": (s.measured_m - s.doc_m).abs(),
        })).collect::<Vec<_>>(),
        "panels": draft.panels.iter().enumerate().map(|(pi, p)| json!({
            "name": p.name,
            "style": p.style,
            "kind": p.kind,
            "placement_rule": p.rule,
            "top_z_m": p.top_z,
            "bottom_z_m": p.bottom_z,
            "anchor_error_m": 0.0,
            "sleeve": p.sleeve,
            "compressive": p.kind == "wrap" && body_doc.quantity(&p.station).map(|c| p.target_m < c * 0.999).unwrap_or(false),
            "rings": p.rings.iter().map(|r| json!({
                "z_m": r.z,
                "closure": r.closure.as_str(),
                "target_m": p.target_m,
                "body_perimeter_m": r.body_perimeter,
                "scaled_perimeter_m": r.scaled_perimeter,
                "final_perimeter_m": r.final_perimeter,
            })).collect::<Vec<_>>(),
            "clearance": {
                "min_m": if panel_clearance[pi].gated_count > 0 { json!(panel_clearance[pi].gated_min) } else { Value::Null },
                "mean_m": if panel_clearance[pi].gated_count > 0 { json!(panel_clearance[pi].gated_mean()) } else { Value::Null },
                "vertices": panel_clearance[pi].gated_count,
                "hull_min_m": if panel_clearance[pi].hull_count > 0 { json!(panel_clearance[pi].hull_min) } else { Value::Null },
                "hull_mean_m": if panel_clearance[pi].hull_count > 0 { json!(panel_clearance[pi].hull_mean()) } else { Value::Null },
                "hull_vertices": panel_clearance[pi].hull_count,
            },
        })).collect::<Vec<_>>(),
        "sewing": seam_measurements.iter().map(|(a, ae, b, be, gap)| json!({
            "a": {"panel": a, "edge": ae},
            "b": {"panel": b, "edge": be},
            "gap_m": gap,
        })).collect::<Vec<_>>(),
        "adjacencies": draft.adjacencies.iter().map(|a| json!({
            "a": {"panel": a.a_panel, "edge": a.a_edge},
            "b": {"panel": a.b_panel, "edge": a.b_edge},
            "reason": a.reason,
        })).collect::<Vec<_>>(),
        "transfer": {
            "max_sampled_mass_delta_ratio": max_delta_ratio,
            "bar": 0.05,
            "denominator": "sampled-multiset (body vertices the correspondence sampled)",
        },
        "census": {
            "meshes": census.meshes,
            "primitives": census.primitives,
            "morph_targets": census.morph_targets,
            "joints": census.joints,
            "vertices": vertex_count,
            "triangles": tri_count,
            "all_vertices_weighted": census.weighted,
        },
        "thresholds": {
            "station_check_bar_m": thresholds.station_bar_m,
            "perimeter_bar_m": 0.001,
            "clearance_min_m": 0.0005,
            "clearance_mean_range_m": [0.001, 0.010],
            "seam_gap_bar_m": constants.seam_gap_bar_m,
            "transfer_mass_bar": 0.05,
            "thresholds_from_measured_distribution": false,
            "note": thresholds.note,
        },
    })
}

#[cfg(test)]
mod signed_clearance_tests {
    use super::*;

    fn plane_body() -> BodySurface {
        // Two triangles forming a 2x2 quad in the z=0 plane,
        // wound so the normal is +z (outward).
        BodySurface {
            positions: vec![
                [-1.0, -1.0, 0.0],
                [1.0, -1.0, 0.0],
                [1.0, 1.0, 0.0],
                [-1.0, 1.0, 0.0],
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            joints: Vec::new(),
            weights: Vec::new(),
            class_mass: Vec::new(),
            joint_names: Vec::new(),
            joint_positions: Vec::new(),
            inverse_bind_matrices: Vec::new(),
            skeleton_root: None,
            glb_json: Value::Null,
            file_sha256: String::new(),
            part_names: Vec::new(),
            vertex_part: Vec::new(),
            part_index_ranges: Vec::new(),
            vertex_count_total: 4,
        }
    }

    #[test]
    fn signed_clearance_distinguishes_inside_from_outside() {
        let body = plane_body();
        let verts = vec![[0.0f32, 0.0, 0.005], [0.0, 0.0, -0.020]];
        let s = measure_signed_clearance(&verts, &body);
        assert!((s[0].signed_m - 0.005).abs() < 1e-9, "outside: {}", s[0].signed_m);
        assert!((s[1].signed_m + 0.020).abs() < 1e-9, "inside: {}", s[1].signed_m);
        // The unsigned measurement this replaces returned
        // +0.020 for the inside point (the L-201 defect).
        let u = measure_clearance(&verts, &body);
        assert!(u[1] < 0.0, "signed wrapper must keep the sign: {}", u[1]);
    }

    #[test]
    fn conform_lifts_inside_vertex_to_target() {
        let body = plane_body();
        let mut verts = vec![[0.0f32, 0.0, -0.020], [0.5, 0.5, 0.005], [-0.5, -0.5, 0.010]];
        let geoms = vec![PanelGeometry {
            rings: Vec::new(),
            indices: vec![0, 1, 2],
        }];
        let stats = conform_to_body(&mut verts, &geoms, &body);
        assert!(stats.residual_min_m >= CONFORM_TARGET_M - 1e-6, "residual {}", stats.residual_min_m);
        assert!((verts[0][2] as f64 - CONFORM_TARGET_M).abs() < 1e-4, "lifted z {}", verts[0][2]);
        assert_eq!(verts[2], [-0.5, -0.5, 0.010], "far vertex untouched");
    }
}
