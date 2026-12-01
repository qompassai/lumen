//! DRAFT stage (design §3.2–§3.5): vertical placement,
//! cross-sections, ring construction, sewing determination.
//! The draft is a pure function of the verified inputs and
//! the body surface; it is emitted as `garment-draft/1`, the
//! hand surface's working document, and LOFT consumes
//! exactly what the draft carries.

use serde_json::{json, Value};

use crate::body::{
    assemble_loop, chain_segments, filter_classes, offset_ring, plane_segments, perimeter,
    resample_ring, slice_arc, arc_position_at_angle, BodySurface, Closure, Plane, RingFrame,
    CLASS_ARM_L, CLASS_ARM_R, CLASS_LEG_L, CLASS_LEG_R, CLASS_TORSO,
};
use crate::error::{GwbError, GwbResult};
use crate::inputs::{AnchorsDoc, BodyDoc, Constants, PanelSheet, ResolvedDoc};

pub struct StationCheck {
    pub station: String,
    pub doc_m: f64,
    pub measured_m: f64,
    /// True when the station's section on this body is a
    /// fused silhouette (an arm fused to the torso side):
    /// the measured quantity (arc + chord of the fused
    /// section) is not the same kind of quantity as the
    /// document's free-tube circumference, so the check is
    /// reported but does not gate.
    pub fused: bool,
    /// The height the measurement was taken at: the station
    /// height for torso/leg stations; for arm stations the
    /// sleeve's bottom (tube) ring height, since the section
    /// at the shoulder height cuts the shoulder mass, not
    /// the arm tube the document describes.
    pub measured_at_z: f64,
}

pub struct DraftRing {
    pub frame: RingFrame,
    pub points_uv: Vec<[f64; 2]>,
    pub points: Vec<[f64; 3]>,
    pub body_perimeter: f64,
    pub scaled_perimeter: f64,
    pub final_perimeter: f64,
    pub closure: Closure,
    pub z: f64,
}

pub struct DraftPanel {
    pub name: String,
    pub material_slot: String,
    pub style: String,
    pub kind: &'static str, // "wrap" | "arc"
    pub rule: &'static str, // "D-1" | "D-2"
    pub top_z: f64,
    pub bottom_z: f64,
    pub station: String,
    pub classes: Vec<usize>,
    pub aspect_rad: Option<f64>,
    pub target_m: f64,
    pub rings: Vec<DraftRing>,
    /// Sleeve panels draft as caps on fused arms: realized
    /// ring perimeters are recorded as fused-arm deviations,
    /// not gated against the sheet's tube circumference.
    pub sleeve: bool,
}

pub struct SewnPair {
    pub a_panel: String,
    pub a_edge: &'static str,
    pub b_panel: String,
    pub b_edge: &'static str,
    pub max_gap_m: f64,
}

pub struct Adjacency {
    pub a_panel: String,
    pub a_edge: &'static str,
    pub b_panel: String,
    pub b_edge: &'static str,
    pub reason: String,
}

pub struct Draft {
    pub panels: Vec<DraftPanel>,
    pub sewing: Vec<SewnPair>,
    pub adjacencies: Vec<Adjacency>,
    pub station_checks: Vec<StationCheck>,
}

fn classes_for(sheet: &PanelSheet) -> GwbResult<Vec<usize>> {
    let station = sheet.anchor_station.as_str();
    if station.contains("upper_arm") {
        let name = sheet.name.to_lowercase();
        if name.contains("left") || name.ends_with("_l") {
            return Ok(vec![CLASS_ARM_L]);
        }
        if name.contains("right") || name.ends_with("_r") {
            return Ok(vec![CLASS_ARM_R]);
        }
        return Err(GwbError::new(
            "GWB-ASPECT",
            format!(
                "sleeve panel `{}` does not name a side; its arm region cannot be determined",
                sheet.name
            ),
        ));
    }
    if station.contains("hip") {
        return Ok(vec![CLASS_TORSO, CLASS_LEG_L, CLASS_LEG_R]);
    }
    if station.contains("thigh") {
        return Ok(vec![CLASS_LEG_L, CLASS_LEG_R]);
    }
    if station.contains("bust")
        || station.contains("waist")
        || station.contains("neck")
        || station.contains("chest")
    {
        return Ok(vec![CLASS_TORSO]);
    }
    Ok(vec![CLASS_TORSO, CLASS_ARM_L, CLASS_ARM_R, CLASS_LEG_L, CLASS_LEG_R])
}

fn ring_heights(top: f64, height: f64, spacing_max: f64) -> Vec<f64> {
    let steps = ((height / spacing_max).ceil() as usize).max(1);
    (0..=steps)
        .map(|k| top - height * (k as f64) / (steps as f64))
        .collect()
}

/// The body loop (2D frame coords + frame) at one height for
/// one class set, or a GWB-FIT refusal naming the context.
fn body_loop(
    body: &BodySurface,
    plane: &Plane,
    frame_centre: Option<[f64; 3]>,
    u: [f64; 3],
    v: [f64; 3],
    classes: &[usize],
    context: &str,
) -> GwbResult<(RingFrame, Vec<[f64; 2]>, Closure, f64)> {
    body_loop_filtered(body, plane, frame_centre, u, v, classes, context, None)
}

/// `axis_filter`: for arm-axis sections, keep only segments
/// whose midpoint lies within the given radius of the arm
/// axis line — the tilted section plane also cuts the
/// torso's shoulder-class surface far from the arm, and
/// those arcs are not the arm tube.
#[allow(clippy::too_many_arguments)]
fn body_loop_filtered(
    body: &BodySurface,
    plane: &Plane,
    frame_centre: Option<[f64; 3]>,
    u: [f64; 3],
    v: [f64; 3],
    classes: &[usize],
    context: &str,
    axis_filter: Option<([f64; 3], [f64; 3], f64)>,
) -> GwbResult<(RingFrame, Vec<[f64; 2]>, Closure, f64)> {
    let segments = plane_segments(body, plane);
    let segments: Vec<crate::body::Segment> = match axis_filter {
        Some((point, dir, radius)) => segments
            .into_iter()
            .filter(|s| {
                let mid = [
                    (s.a[0] + s.b[0]) / 2.0,
                    (s.a[1] + s.b[1]) / 2.0,
                    (s.a[2] + s.b[2]) / 2.0,
                ];
                let rel = crate::body::sub(mid, point);
                let along = crate::body::dot(rel, dir);
                let perp = crate::body::sub(rel, [dir[0] * along, dir[1] * along, dir[2] * along]);
                crate::body::dot(perp, perp) <= radius * radius
            })
            .collect(),
        None => segments,
    };
    let filtered = filter_classes(&segments, classes);
    let chains = chain_segments(&filtered);
    // Drop fragment chains: weight painting on fused bodies
    // leaves small same-class patches on neighbouring regions
    // (torso-dominant specks on an arm's surface). A fragment
    // under 0.015 m cannot be a region's section arc; the
    // region's true arcs are long. If everything is a
    // fragment, keep the longest chain.
    let chain_len = |c: &crate::body::Polyline| -> f64 {
        c.points
            .windows(2)
            .map(|w| crate::body::sub(w[1], w[0]))
            .map(|d| crate::body::dot(d, d).sqrt())
            .sum()
    };
    let longest = chains.iter().map(|c| chain_len(c)).fold(0.0f64, f64::max);
    let chains: Vec<crate::body::Polyline> = if longest >= 0.015 {
        chains
            .into_iter()
            .filter(|c| chain_len(c) >= 0.015)
            .collect()
    } else {
        chains
            .into_iter()
            .max_by(|a, b| {
                chain_len(a)
                    .partial_cmp(&chain_len(b))
                    .unwrap_or(std::cmp::Ordering::Equal)
            })
            .into_iter()
            .collect()
    };
    // Frame centre: for horizontal rings the loop's own
    // centroid; for axis rings the axis point given.
    let centre3 = if frame_centre.is_none() {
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
            return Err(GwbError::new(
                "GWB-FIT",
                format!("no body section segments for {context}"),
            ));
        }
        [c[0] / n as f64, plane.origin[1], c[2] / n as f64]
    } else {
        frame_centre.unwrap()
    };
    let frame = RingFrame {
        centre: centre3,
        u,
        v,
    };
    let (loop2d, closure) = assemble_loop(&chains, &frame).ok_or_else(|| {
        GwbError::new(
            "GWB-FIT",
            format!("body section for {context} does not assemble into a ring loop"),
        )
    })?;
    let per = perimeter(&loop2d);
    Ok((frame, loop2d, closure, per))
}

/// Draft all panels. `station_check_bar_m` is applied by the
/// caller after the residual distribution is known; drafting
/// itself records the checks and refuses only beyond the
/// hard wrong-body bound (0.050 m, see the record §4).
pub fn draft(
    resolved: &ResolvedDoc,
    body_doc: &BodyDoc,
    anchors: Option<&AnchorsDoc>,
    body: &BodySurface,
    constants: &Constants,
) -> GwbResult<Draft> {
    let n = constants.ring_vertices;
    let mut panels: Vec<DraftPanel> = Vec::new();
    let mut station_checks: Vec<StationCheck> = Vec::new();
    let mut checked_stations: Vec<String> = Vec::new();

    for sheet in &resolved.panels {
        // §2.3 item 2: station_z must exist for the anchor
        // station (refuses GWB-STATION-Z by name).
        let _station_z = body_doc.station_z(&sheet.anchor_station, &sheet.name)?;
        let mut classes = classes_for(sheet)?;
        let (top_z, rule) = match anchors.and_then(|a| a.top_z(&sheet.name)) {
            Some(z) => (z, "D-1"),
            None => (sheet.anchor_z_m, "D-2"),
        };
        let bottom_z = top_z - sheet.height_m;
        // A panel's region follows its span, not only its
        // anchor station: a panel hanging from the waist into
        // the leg region (a skirt) drafts on torso + legs,
        // because the pelvis surface below the hip line is
        // leg-weighted in the body's skinning.
        if !classes.contains(&CLASS_LEG_L) {
            if let Ok(hip_z) = body_doc.station_z("circumference:hip", &sheet.name) {
                // The pelvis blend band extends above the hip
                // station line: a panel whose span reaches
                // within 0.06 m above the hip line already
                // drafts on leg-weighted surface.
                if bottom_z < hip_z + 0.06 {
                    classes.push(CLASS_LEG_L);
                    classes.push(CLASS_LEG_R);
                }
            }
        }
        let heights = ring_heights(top_z, sheet.height_m, constants.ring_spacing_max_m);
        let is_sleeve = sheet.anchor_station.contains("upper_arm");

        // Panel kind: a circumference panel whose sheet
        // circumference covers the station's is a wrap; a
        // partial circumference or a width panel is an arc.
        let (kind, target_m) = match (sheet.circumference_m, sheet.width_m) {
            (Some(c), _) => {
                let station_c = body_doc.quantity(&sheet.anchor_station).ok_or_else(|| {
                    GwbError::new(
                        "GWB-FIT",
                        format!(
                            "panel `{}` references quantity `{}` absent from body `{}`",
                            sheet.name, sheet.anchor_station, body_doc.id
                        ),
                    )
                })?;
                if c / station_c >= constants.wrap_ratio_min {
                    ("wrap", c)
                } else {
                    ("arc", c)
                }
            }
            (None, Some(w)) => ("arc", w),
            (None, None) => {
                return Err(GwbError::new(
                    "GWB-FIT",
                    format!(
                        "panel `{}` carries neither circumference_m nor width_m",
                        sheet.name
                    ),
                ))
            }
        };

        // Arm axis for sleeve panels.
        let arm_axis = if is_sleeve {
            let (shoulder_name, elbow_name) = if classes == [CLASS_ARM_L] {
                ("LeftArm", "LeftForeArm")
            } else {
                ("RightArm", "RightForeArm")
            };
            let s = body.joint_position(shoulder_name).ok_or_else(|| {
                GwbError::new(
                    "GWB-BODY-SKELETON",
                    format!("body GLB skeleton has no joint `{shoulder_name}` for sleeve panel `{}`", sheet.name),
                )
            })?;
            let e = body.joint_position(elbow_name).ok_or_else(|| {
                GwbError::new(
                    "GWB-BODY-SKELETON",
                    format!("body GLB skeleton has no joint `{elbow_name}` for sleeve panel `{}`", sheet.name),
                )
            })?;
            if (e[1] - s[1]).abs() < 0.05 {
                return Err(GwbError::new(
                    "GWB-FIT",
                    format!(
                        "sleeve panel `{}`: arm axis is near-horizontal (shoulder y {:.3}, elbow y {:.3}); \
                         height-parameterized sleeve rings are undefined in v1",
                        sheet.name, s[1], e[1]
                    ),
                ));
            }
            Some((s, e))
        } else {
            None
        };

        // The anchor-station body loop (for the station check
        // and, for arcs, the slice parameterization). For
        // sleeve panels the sheet circumference describes the
        // arm tube, so the loop of record is the sleeve's
        // bottom (tube) ring section, not the shoulder-height
        // section, which cuts the shoulder mass.
        let station_z = body_doc.station_z(&sheet.anchor_station, &sheet.name)?;
        let measure_z = if is_sleeve { bottom_z } else { station_z };
        let (anchor_frame, anchor_loop, anchor_closure, anchor_perimeter) = loop_at(
            body,
            measure_z,
            &classes,
            arm_axis,
            &format!("panel `{}` anchor station {}", sheet.name, sheet.anchor_station),
        )?;
        if !checked_stations.contains(&sheet.anchor_station) {
            checked_stations.push(sheet.anchor_station.clone());
            if let Some(doc_c) = body_doc.quantity(&sheet.anchor_station) {
                station_checks.push(StationCheck {
                    station: sheet.anchor_station.clone(),
                    doc_m: doc_c,
                    measured_m: anchor_perimeter,
                    measured_at_z: measure_z,
                    fused: is_sleeve,
                });
            }
        }

        let aspect_rad = if kind == "arc" {
            let a = anchors
                .and_then(|an| an.aspect(&sheet.name))
                .or_else(|| {
                    let lower = sheet.name.to_lowercase();
                    constants
                        .aspect_keywords
                        .iter()
                        .find(|(kw, _)| lower.contains(kw))
                        .map(|(_, angle)| *angle)
                })
                .ok_or_else(|| {
                    GwbError::new(
                        "GWB-ASPECT",
                        format!(
                            "flat/arc panel `{}`: aspect cannot be determined from the anchors \
                             document or the draft-constants keyword table",
                            sheet.name
                        ),
                    )
                })?;
            Some(a)
        } else {
            None
        };

        // Ease scale for wrap panels: sheet circumference over
        // the anchor body loop; the anchor ring itself is
        // bisected to the sheet value exactly (design §3.3).
        // Sleeve exception (fused arms): the anchor loop is an
        // arc + chord of a fused section, not the arm tube, so
        // the ease is the sheet circumference over the
        // DOCUMENT's station circumference, applied about the
        // arm axis, and no ring is bisected to the sheet value
        // (a fused arm has no free tube to realize it on).
        let ease = if kind == "wrap" && is_sleeve {
            let doc_c = body_doc.quantity(&sheet.anchor_station).ok_or_else(|| {
                GwbError::new(
                    "GWB-FIT",
                    format!(
                        "sleeve panel `{}`: body document carries no quantity for station {}",
                        sheet.name, sheet.anchor_station
                    ),
                )
            })?;
            target_m / doc_c
        } else if kind == "wrap" {
            target_m / anchor_perimeter
        } else {
            1.0
        };
        // Arc point count from the anchor ring.
        let arc_k = if kind == "arc" {
            let anchor_ring = resample_ring(&anchor_loop, n);
            let p = perimeter(&anchor_ring);
            (((n as f64) * target_m / p).round() as usize).max(2)
        } else {
            n
        };

        let mut rings: Vec<DraftRing> = Vec::new();
        for &h in &heights {
            let (frame, loop2d, closure, body_per) = loop_at(
                body,
                h,
                &classes,
                arm_axis,
                &format!("panel `{}` ring at height {:.3}", sheet.name, h),
            )?;
            let ring = resample_ring(&loop2d, n);
            if kind == "wrap" {
                let cen = crate::body::centroid(&ring);
                let (scaled, scaled_per) = if is_sleeve {
                    // Scale about the frame origin: the arm
                    // axis point.
                    let pts: Vec<[f64; 2]> =
                        ring.iter().map(|p| [p[0] * ease, p[1] * ease]).collect();
                    let per = perimeter(&pts);
                    (pts, per)
                } else if (h - measure_z).abs() < 1e-9 {
                    scale_to(&ring, cen, target_m, constants)
                } else {
                    let pts: Vec<[f64; 2]> = ring
                        .iter()
                        .map(|p| [cen[0] + (p[0] - cen[0]) * ease, cen[1] + (p[1] - cen[1]) * ease])
                        .collect();
                    let per = perimeter(&pts);
                    (pts, per)
                };
                let offset = offset_ring(&scaled, constants.clearance_m, true);
                let final_per = perimeter(&offset);
                rings.push(DraftRing {
                    frame,
                    points: offset.iter().map(|p| frame.to_3d(*p)).collect(),
                    points_uv: offset,
                    body_perimeter: body_per,
                    scaled_perimeter: scaled_per,
                    final_perimeter: final_per,
                    closure,
                    z: h,
                });
            } else {
                let aspect = aspect_rad.unwrap();
                let centre_s = arc_position_at_angle(&ring, aspect);
                let slice = slice_arc(&ring, centre_s, target_m, arc_k);
                let slice_len = crate::body::perimeter_open(&slice);
                let offset = offset_ring(&slice, constants.clearance_m, false);
                let final_len = crate::body::perimeter_open(&offset);
                rings.push(DraftRing {
                    frame,
                    points: offset.iter().map(|p| frame.to_3d(*p)).collect(),
                    points_uv: offset,
                    body_perimeter: body_per,
                    scaled_perimeter: slice_len,
                    final_perimeter: final_len,
                    closure,
                    z: h,
                });
            }
            let _ = anchor_frame;
            let _ = anchor_closure;
        }

        panels.push(DraftPanel {
            name: sheet.name.clone(),
            material_slot: sheet.material_slot.clone(),
            style: resolved.style_for(&sheet.material_slot)?.to_string(),
            kind,
            rule,
            top_z,
            bottom_z,
            station: sheet.anchor_station.clone(),
            classes,
            aspect_rad,
            target_m,
            rings,
            sleeve: is_sleeve,
        });
    }

    // Sewing determination (design §3.5): edges at the same
    // station and height whose drafted arcs coincide within
    // the weld tolerance are sewn-required; adjacent edges
    // that miss are recorded as adjacencies with the reason.
    let mut sewing = Vec::new();
    let mut adjacencies = Vec::new();
    for i in 0..panels.len() {
        for j in (i + 1)..panels.len() {
            if panels[i].station != panels[j].station {
                continue;
            }
            for (ei, zi) in [("top", panels[i].top_z), ("bottom", panels[i].bottom_z)] {
                for (ej, zj) in [("top", panels[j].top_z), ("bottom", panels[j].bottom_z)] {
                    if (zi - zj).abs() > constants.weld_tolerance_m {
                        continue;
                    }
                    let ri = edge_ring(&panels[i], ei);
                    let rj = edge_ring(&panels[j], ej);
                    let gap = edge_gap(ri, rj);
                    if gap <= constants.weld_tolerance_m {
                        sewing.push(SewnPair {
                            a_panel: panels[i].name.clone(),
                            a_edge: ei,
                            b_panel: panels[j].name.clone(),
                            b_edge: ej,
                            max_gap_m: gap,
                        });
                    } else {
                        adjacencies.push(Adjacency {
                            a_panel: panels[i].name.clone(),
                            a_edge: ei,
                            b_panel: panels[j].name.clone(),
                            b_edge: ej,
                            reason: format!(
                                "same station and height but drafted edges miss by {gap:.4} m \
                                 (circumference/scale mismatch); not sewn-required"
                            ),
                        });
                    }
                }
            }
        }
    }

    Ok(Draft {
        panels,
        sewing,
        adjacencies,
        station_checks,
    })
}

fn edge_ring<'a>(panel: &'a DraftPanel, edge: &str) -> &'a DraftRing {
    if edge == "top" {
        &panel.rings[0]
    } else {
        panel.rings.last().unwrap()
    }
}

/// Max pointwise distance between two edge rings, compared
/// over their shared arc parameter range by index fraction.
fn edge_gap(a: &DraftRing, b: &DraftRing) -> f64 {
    let (short, long) = if a.points.len() <= b.points.len() {
        (a, b)
    } else {
        (b, a)
    };
    let mut max_gap = 0.0f64;
    for (i, p) in short.points.iter().enumerate() {
        let frac = if short.points.len() > 1 {
            i as f64 / (short.points.len() - 1) as f64
        } else {
            0.0
        };
        let j = (frac * (long.points.len() - 1) as f64).round() as usize;
        let q = long.points[j.min(long.points.len() - 1)];
        let d = ((p[0] - q[0]).powi(2) + (p[1] - q[1]).powi(2) + (p[2] - q[2]).powi(2)).sqrt();
        if d > max_gap {
            max_gap = d;
        }
    }
    max_gap
}

/// The body loop at a height: horizontal plane for torso /
/// hip / leg panels, arm-axis plane for sleeve panels.
fn loop_at(
    body: &BodySurface,
    h: f64,
    classes: &[usize],
    arm_axis: Option<([f64; 3], [f64; 3])>,
    context: &str,
) -> GwbResult<(RingFrame, Vec<[f64; 2]>, Closure, f64)> {
    match arm_axis {
        None => {
            let plane = Plane {
                origin: [0.0, h, 0.0],
                normal: [0.0, 1.0, 0.0],
            };
            body_loop(
                body,
                &plane,
                None,
                [1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0],
                classes,
                context,
            )
        }
        Some((s, e)) => {
            let t = (h - s[1]) / (e[1] - s[1]);
            let mut centre = [
                s[0] + (e[0] - s[0]) * t,
                s[1] + (e[1] - s[1]) * t,
                s[2] + (e[2] - s[2]) * t,
            ];
            // The section plane through the shoulder joint
            // centre cuts the shoulder mass, where no arm tube
            // exists yet; clamp ring centres to at least
            // 0.015 m along the axis from the shoulder joint.
            let axis_len = crate::body::dot(
                crate::body::sub(e, s),
                crate::body::sub(e, s),
            )
            .sqrt();
            let along = t * axis_len;
            if along < 0.015 {
                let dir = crate::body::normalize(crate::body::sub(e, s));
                centre = [
                    s[0] + dir[0] * 0.015,
                    s[1] + dir[1] * 0.015,
                    s[2] + dir[2] * 0.015,
                ];
            }
            let axis = crate::body::normalize(crate::body::sub(e, s));
            let front = [0.0, 0.0, 1.0];
            let d = crate::body::dot(front, axis);
            let v = crate::body::normalize([
                front[0] - axis[0] * d,
                front[1] - axis[1] * d,
                front[2] - axis[2] * d,
            ]);
            let u = crate::body::cross(v, axis);
            let plane = Plane {
                origin: centre,
                normal: axis,
            };
            body_loop_filtered(
                body,
                &plane,
                Some(centre),
                u,
                v,
                classes,
                context,
                Some((s, axis, 0.09)),
            )
        }
    }
}

/// Scale a resampled ring about its centroid to the target
/// perimeter by bisection (design §3.3: bounds and iteration
/// count from draft-constants/1).
fn scale_to(
    ring: &[[f64; 2]],
    cen: [f64; 2],
    target: f64,
    constants: &Constants,
) -> (Vec<[f64; 2]>, f64) {
    let scaled = |s: f64| -> Vec<[f64; 2]> {
        ring.iter()
            .map(|p| [cen[0] + (p[0] - cen[0]) * s, cen[1] + (p[1] - cen[1]) * s])
            .collect()
    };
    let (mut lo, mut hi) = (constants.scale_lo, constants.scale_hi);
    for _ in 0..constants.scale_iterations {
        let mid = (lo + hi) / 2.0;
        if perimeter(&scaled(mid)) < target {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    let s = (lo + hi) / 2.0;
    let pts = scaled(s);
    let per = perimeter(&pts);
    (pts, per)
}

impl Draft {
    /// Emit the draft as a `garment-draft/1` document.
    pub fn to_doc(
        &self,
        resolved: &ResolvedDoc,
        body_doc: &BodyDoc,
        body_glb_sha256: &str,
        anchors_freeze: Option<&str>,
        constants: &Constants,
    ) -> Value {
        let panels: Vec<Value> = self
            .panels
            .iter()
            .map(|p| {
                json!({
                    "name": p.name,
                    "material": p.material_slot,
                    "style": p.style,
                    "kind": p.kind,
                    "placement_rule": p.rule,
                    "top_z_m": p.top_z,
                    "bottom_z_m": p.bottom_z,
                    "station": p.station,
                    "classes": p.classes,
                    "aspect_rad": p.aspect_rad,
                    "target_m": p.target_m,
                    "sleeve": p.sleeve,
                    "rings": p.rings.iter().map(|r| json!({
                        "z_m": r.z,
                        "closure": r.closure.as_str(),
                        "frame": {
                            "centre": r.frame.centre,
                            "u": r.frame.u,
                            "v": r.frame.v,
                        },
                        "points_uv": r.points_uv,
                        "body_perimeter_m": r.body_perimeter,
                        "scaled_perimeter_m": r.scaled_perimeter,
                        "final_perimeter_m": r.final_perimeter,
                    })).collect::<Vec<_>>(),
                })
            })
            .collect();
        json!({
            "format": "garment-draft/1",
            "version": 1,
            "id": format!("{}-draft", resolved.template_id),
            "inputs": {
                "resolved": {"id": resolved.template_id, "freeze": resolved.loaded.freeze, "dialect": resolved.loaded.dialect},
                "body": {"id": body_doc.id, "freeze": body_doc.loaded.freeze},
                "body_glb_sha256": body_glb_sha256,
                "anchors_freeze": anchors_freeze,
                "constants_freeze": constants.freeze,
            },
            "panels": panels,
            "sewing": self.sewing.iter().map(|s| json!({
                "a": {"panel": s.a_panel, "edge": s.a_edge},
                "b": {"panel": s.b_panel, "edge": s.b_edge},
                "draft_gap_m": s.max_gap_m,
            })).collect::<Vec<_>>(),
            "adjacencies": self.adjacencies.iter().map(|a| json!({
                "a": {"panel": a.a_panel, "edge": a.a_edge},
                "b": {"panel": a.b_panel, "edge": a.b_edge},
                "reason": a.reason,
            })).collect::<Vec<_>>(),
            "station_checks": self.station_checks.iter().map(|s| json!({
                "station": s.station,
                "doc_m": s.doc_m,
                "measured_m": s.measured_m,
                "measured_at_z": s.measured_at_z,
                "fused": s.fused,
                "residual_m": (s.measured_m - s.doc_m).abs(),
            })).collect::<Vec<_>>(),
        })
    }

    /// Rebuild the in-memory draft from a `garment-draft/1`
    /// document (the hand surface's entry: a draft edited in
    /// Blender is lofted from exactly these rings).
    pub fn from_doc(doc: &Value) -> GwbResult<Draft> {
        let format = doc
            .get("format")
            .and_then(Value::as_str)
            .unwrap_or("");
        if format != "garment-draft/1" {
            return Err(GwbError::new(
                "GWB-INPUT-KIND",
                format!("expected garment-draft/1; got `{format}`"),
            ));
        }
        let mut panels = Vec::new();
        for p in doc
            .get("panels")
            .and_then(Value::as_array)
            .ok_or_else(|| GwbError::field("draft: missing panels".into()))?
        {
            let getf = |k: &str| -> GwbResult<f64> {
                p.get(k)
                    .and_then(Value::as_f64)
                    .ok_or_else(|| GwbError::field(format!("draft panel: missing `{k}`")))
            };
            let mut rings = Vec::new();
            for r in p
                .get("rings")
                .and_then(Value::as_array)
                .ok_or_else(|| GwbError::field("draft panel: missing rings".into()))?
            {
                let frame_v = r
                    .get("frame")
                    .ok_or_else(|| GwbError::field("draft ring: missing frame".into()))?;
                let vec3 = |k: &str| -> GwbResult<[f64; 3]> {
                    let a = frame_v
                        .get(k)
                        .and_then(Value::as_array)
                        .ok_or_else(|| GwbError::field(format!("draft frame: missing `{k}`")))?;
                    Ok([
                        a[0].as_f64().unwrap_or(0.0),
                        a[1].as_f64().unwrap_or(0.0),
                        a[2].as_f64().unwrap_or(0.0),
                    ])
                };
                let frame = RingFrame {
                    centre: vec3("centre")?,
                    u: vec3("u")?,
                    v: vec3("v")?,
                };
                let points_uv: Vec<[f64; 2]> = r
                    .get("points_uv")
                    .and_then(Value::as_array)
                    .ok_or_else(|| GwbError::field("draft ring: missing points_uv".into()))?
                    .iter()
                    .map(|pt| {
                        let a = pt.as_array().unwrap();
                        [a[0].as_f64().unwrap_or(0.0), a[1].as_f64().unwrap_or(0.0)]
                    })
                    .collect();
                let closure = match r.get("closure").and_then(Value::as_str) {
                    Some("hull") => Closure::Hull,
                    Some("hull-contained") => Closure::HullContained,
                    Some("chord") => Closure::Chord,
                    _ => Closure::Single,
                };
                rings.push(DraftRing {
                    frame,
                    points: points_uv.iter().map(|pt| frame.to_3d(*pt)).collect(),
                    points_uv,
                    body_perimeter: r
                        .get("body_perimeter_m")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                    scaled_perimeter: r
                        .get("scaled_perimeter_m")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                    final_perimeter: r
                        .get("final_perimeter_m")
                        .and_then(Value::as_f64)
                        .unwrap_or(0.0),
                    closure,
                    z: r.get("z_m").and_then(Value::as_f64).unwrap_or(0.0),
                });
            }
            panels.push(DraftPanel {
                name: p
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                material_slot: p
                    .get("material")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                style: p
                    .get("style")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                kind: if p.get("kind").and_then(Value::as_str) == Some("arc") {
                    "arc"
                } else {
                    "wrap"
                },
                rule: if p.get("placement_rule").and_then(Value::as_str) == Some("D-1") {
                    "D-1"
                } else {
                    "D-2"
                },
                top_z: getf("top_z_m")?,
                bottom_z: getf("bottom_z_m")?,
                station: p
                    .get("station")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string(),
                classes: p
                    .get("classes")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(Value::as_u64)
                            .map(|v| v as usize)
                            .collect()
                    })
                    .unwrap_or_default(),
                aspect_rad: p.get("aspect_rad").and_then(Value::as_f64),
                target_m: getf("target_m")?,
                rings,
                sleeve: p.get("sleeve").and_then(Value::as_bool).unwrap_or(false),
            });
        }
        let mut sewing = Vec::new();
        if let Some(list) = doc.get("sewing").and_then(Value::as_array) {
            for s in list {
                let (ap, ae) = (
                    s["a"]["panel"].as_str().unwrap_or("").to_string(),
                    if s["a"]["edge"].as_str() == Some("top") { "top" } else { "bottom" },
                );
                let (bp, be) = (
                    s["b"]["panel"].as_str().unwrap_or("").to_string(),
                    if s["b"]["edge"].as_str() == Some("top") { "top" } else { "bottom" },
                );
                sewing.push(SewnPair {
                    a_panel: ap,
                    a_edge: ae,
                    b_panel: bp,
                    b_edge: be,
                    max_gap_m: s.get("draft_gap_m").and_then(Value::as_f64).unwrap_or(0.0),
                });
            }
        }
        let mut station_checks = Vec::new();
        if let Some(list) = doc.get("station_checks").and_then(Value::as_array) {
            for s in list {
                station_checks.push(StationCheck {
                    station: s.get("station").and_then(Value::as_str).unwrap_or("").to_string(),
                    doc_m: s.get("doc_m").and_then(Value::as_f64).unwrap_or(0.0),
                    measured_m: s.get("measured_m").and_then(Value::as_f64).unwrap_or(0.0),
                    measured_at_z: s.get("measured_at_z").and_then(Value::as_f64).unwrap_or(0.0),
                    fused: s.get("fused").and_then(Value::as_bool).unwrap_or(false),
                });
            }
        }
        Ok(Draft {
            panels,
            sewing,
            adjacencies: Vec::new(),
            station_checks,
        })
    }
}
