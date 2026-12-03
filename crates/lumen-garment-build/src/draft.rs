//! DRAFT stage (design §3.2–§3.5): vertical placement,
//! cross-sections, ring construction, sewing determination.
//! The draft is a pure function of the verified inputs and
//! the body surface; it is emitted as `garment-draft/1`, the
//! hand surface's working document, and LOFT consumes
//! exactly what the draft carries.

use serde_json::{json, Value};

use crate::body::{
    assemble_loop_traced, offset_ring, plane_segments, perimeter, point_triangle_closest,
    resample_ring, ring_walk_order, section_chains, slice_arc, arc_position_at_angle, BodySurface,
    Closure, Plane, RingFrame, CLASS_ARM_L, CLASS_ARM_R, CLASS_LEG_L, CLASS_LEG_R, CLASS_TORSO,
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
    /// True when the armhole stage replaced this ring's
    /// chord joins with armhole dips: `points` then leaves
    /// the ring plane at the sides, while `points_uv` keeps
    /// the planar draft (the draft document carries the dip
    /// as `points_3d` so the hand surface round-trips it).
    pub armhole: bool,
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
    /// Ring-budget class (see `budget_class`): the class
    /// whose `ring_budgets` entry set this panel's ring
    /// vertex count.
    pub budget_class: &'static str,
    /// State-variant carriage (AUTHORING-SPEC A2): a panel
    /// with `variant_of` set is an alternative state of the
    /// named base panel, never a co-worn piece; `state`
    /// names its state. Both travel from the resolved
    /// document's panel sheet.
    pub state: Option<String>,
    pub variant_of: Option<String>,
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
/// The fifth element traces the loop's chord joins (pairs of
/// consecutive loop points) for the armhole stage; it is
/// empty for non-chord closures.
fn body_loop(
    body: &BodySurface,
    plane: &Plane,
    frame_centre: Option<[f64; 3]>,
    u: [f64; 3],
    v: [f64; 3],
    classes: &[usize],
    context: &str,
) -> GwbResult<(RingFrame, Vec<[f64; 2]>, Closure, f64, Vec<([f64; 2], [f64; 2])>)> {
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
) -> GwbResult<(RingFrame, Vec<[f64; 2]>, Closure, f64, Vec<([f64; 2], [f64; 2])>)> {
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
    let chains = section_chains(&segments, classes);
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
    let (loop2d, closure, joins) = assemble_loop_traced(&chains, &frame).ok_or_else(|| {
        GwbError::new(
            "GWB-FIT",
            format!("body section for {context} does not assemble into a ring loop"),
        )
    })?;
    let per = perimeter(&loop2d);
    Ok((frame, loop2d, closure, per, joins))
}

/// The ring-budget class of a panel (AUTHORING-SPEC §4
/// change 2): a pure function of the panel's kind, sleeve
/// status, and body-region classes, so a draft read back
/// from its document recomputes the identical class.
/// Sleeve panels draft on an arm tube (`sleeve`); flat arc
/// panels are `arc`; wrap panels whose region reaches the
/// legs drape (`drape`); the remaining wrap panels are
/// `torso`. The class selects the panel's ring vertex
/// count from the constants' `ring_budgets` table — the
/// density bar G1 scales with coverage and drape, which a
/// single flat count cannot express.
pub fn budget_class(kind: &str, sleeve: bool, classes: &[usize]) -> &'static str {
    if sleeve {
        "sleeve"
    } else if kind == "arc" {
        "arc"
    } else if classes.contains(&CLASS_LEG_L) || classes.contains(&CLASS_LEG_R) {
        "drape"
    } else {
        "torso"
    }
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
    let dip_shells = DipShells::new(body);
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
        // Ring vertex budget for this panel's class
        // (AUTHORING-SPEC §4 change 2).
        let n = constants.ring_budget(budget_class(kind, is_sleeve, &classes));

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
        let (anchor_frame, anchor_loop, anchor_closure, anchor_perimeter, _anchor_joins) = loop_at(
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
        let mut panel_floor: Option<f64> = None;
        for &h in &heights {
            let (frame, loop2d, closure, body_per, joins) = loop_at(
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
                let mut points3d: Vec<[f64; 3]> =
                    offset.iter().map(|p| frame.to_3d(*p)).collect();
                // Armhole stage: a chord-closure ring of a
                // torso wrap panel closes across the arm
                // roots; replace each chord join with an
                // armhole dip so the ring terminates at an
                // armhole boundary instead (design: the
                // armhole drafting tranche). Sleeve panels
                // (arm axis) and arc panels are untouched.
                let mut ring_closure = closure;
                let mut armhole = false;
                if arm_axis.is_none() && closure == Closure::Chord && !joins.is_empty() {
                    let spans = join_spans(&loop2d, &joins, n);
                    if !spans.is_empty() {
                        // The armhole floor for this panel:
                        // scan down from this ring for the
                        // corridor top — the first height
                        // whose section closes as a single
                        // loop — and lift the floor off it.
                        // Computed once per panel.
                        let floor_y = *panel_floor.get_or_insert_with(|| {
                            let mut corridor = h - 0.06;
                            let mut probe = h - 0.005;
                            while probe > h - 0.20 {
                                match loop_at(body, probe, &classes, None, "armhole corridor scan") {
                                    Ok((_, _, c, _, _)) if c == Closure::Single => {
                                        corridor = probe;
                                        break;
                                    }
                                    _ => probe -= 0.005,
                                }
                            }
                            corridor + ARMHOLE_FLOOR_LIFT_M
                        });
                        let dipped = apply_armhole_dips(
                            &mut points3d,
                            &spans,
                            body,
                            &dip_shells,
                            h,
                            floor_y,
                        );
                        if dipped > 0 {
                            ring_closure = Closure::Armhole;
                            armhole = true;
                        }
                    }
                }
                rings.push(DraftRing {
                    frame,
                    points: points3d,
                    points_uv: offset,
                    body_perimeter: body_per,
                    scaled_perimeter: scaled_per,
                    final_perimeter: final_per,
                    closure: ring_closure,
                    z: h,
                    armhole,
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
                    armhole: false,
                });
            }
            let _ = anchor_frame;
            let _ = anchor_closure;
        }

        let bc = budget_class(kind, is_sleeve, &classes);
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
            budget_class: bc,
            state: sheet.state.clone(),
            variant_of: sheet.variant_of.clone(),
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
            // A state variant is an alternative to its base
            // panel, never sewn to anything: the outfit
            // system swaps states, it does not stitch them.
            if panels[i].variant_of.is_some() || panels[j].variant_of.is_some() {
                continue;
            }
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
) -> GwbResult<(RingFrame, Vec<[f64; 2]>, Closure, f64, Vec<([f64; 2], [f64; 2])>)> {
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

// ---- Armhole stage (armhole drafting tranche) ----
//
// A torso wrap panel whose section opens at the arm roots
// drafts its top rings as two arcs closed by straight
// chords, and the chords pass through the arm shells: the
// pattern has no armhole. The armhole stage replaces each
// chord join with a dip: the ring leaves its plane at the
// join's anchors, follows the arm root's front surface
// down, passes under the arm root through the free corridor
// beneath it, and rises along the back surface — the ring
// terminates at an armhole boundary instead of closing
// across the arm root. Same panel set, same materials; only
// chord-closure rings of torso wrap panels change.

/// Clearance the armhole boundary is built at (metres): the
/// draft clearance (2 mm) plus margin for skinning drift,
/// so the boundary holds the build's +1 mm conform floor in
/// pose without conform having to move it.
const ARMHOLE_CLEAR_M: f64 = 0.0035;
/// Outward bulge of the dip's midpoint (metres): the body
/// widens as the boundary descends toward the armpit.
/// Raised 25 -> 33 mm by Amendment 3 and 33 -> 39 mm
/// by Amendment 4 (clearing the medial wall across the
/// fringe patch's whole posed x-extent): exit-vector
/// measurement on the frozen embrace scene showed the
/// settle phase leaves the dip's front-of-centre columns
/// up to 4.3 mm inside the arm shell's medial wall, and
/// those columns sit at the bulge peak (sin(pi t) ~ 1), so
/// the bulge is the lever that moves them out (+7-8 mm at
/// their parameter values, ~3 mm of margin).
const ARMHOLE_BULGE_M: f64 = 0.039;
/// Deepest the dip may descend below its ring plane.
const ARMHOLE_MAX_DROP_M: f64 = 0.20;
/// The armhole floor's lift above the corridor top (the
/// first height below the chord rings whose torso section
/// closes as a single loop): the dip bottom passes just
/// above the corridor, the deepest line that stays clear of
/// the ring below. The arm root's underside, swept through
/// arm motion, reaches far below its bind-pose line — on
/// Prima's frozen embrace scene it reaches 1.2274 against
/// bind lines of 1.2433–1.2764 — so a boundary drafted on
/// the bind envelope alone is overrun in pose; the floor is
/// the motion allowance, drafted from the corridor the way
/// a hand pattern drafts the armhole bottom near the chest
/// line rather than at the arm's rest underside.
const ARMHOLE_FLOOR_LIFT_M: f64 = 0.012;
/// How far below the ring plane the arm-envelope search
/// looks for arm material hanging into the dip's column.
const ARMHOLE_REACH_M: f64 = 0.18;

/// The body shells the armhole boundary must clear — torso
/// and the two arms — as triangle vertex-index triples over
/// `BodySurface::positions`.
pub struct DipShells {
    pub torso: Vec<[usize; 3]>,
    pub arm_l: Vec<[usize; 3]>,
    pub arm_r: Vec<[usize; 3]>,
}

impl DipShells {
    pub fn new(body: &BodySurface) -> DipShells {
        DipShells {
            torso: shell_triangles(body, "Torso", CLASS_TORSO),
            arm_l: shell_triangles(body, "Arm_L", CLASS_ARM_L),
            arm_r: shell_triangles(body, "Arm_R", CLASS_ARM_R),
        }
    }
    fn all(&self) -> [&Vec<[usize; 3]>; 3] {
        [&self.torso, &self.arm_l, &self.arm_r]
    }
    fn arm(&self, side: f64) -> &Vec<[usize; 3]> {
        if side >= 0.0 {
            &self.arm_l
        } else {
            &self.arm_r
        }
    }
}

/// One shell's triangles: from the surface's part ranges
/// when a part name matches (each part is one shell);
/// otherwise the triangles whose every vertex carries at
/// least half its skinning mass in the shell's class.
fn shell_triangles(body: &BodySurface, part_match: &str, class: usize) -> Vec<[usize; 3]> {
    if !body.part_index_ranges.is_empty() {
        for (pi, name) in body.part_names.iter().enumerate() {
            if name.contains(part_match) {
                let (start, count) = body.part_index_ranges[pi];
                return body.indices[start..start + count]
                    .chunks_exact(3)
                    .map(|c| [c[0] as usize, c[1] as usize, c[2] as usize])
                    .collect();
            }
        }
    }
    body.indices
        .chunks_exact(3)
        .filter(|c| c.iter().all(|&vi| body.class_mass[vi as usize][class] >= 0.5))
        .map(|c| [c[0] as usize, c[1] as usize, c[2] as usize])
        .collect()
}

/// Closest signed distance from `p` to one shell:
/// (distance, signed, closest point, unit normal) of the
/// closest triangle, reduced in triangle order for
/// determinism. The sign follows the triangle's winding
/// normal — the same convention as the build stage's
/// signed measurement.
fn shell_signed(
    body: &BodySurface,
    tris: &[[usize; 3]],
    p: [f64; 3],
) -> (f64, f64, [f64; 3], [f64; 3]) {
    let mut best: Option<(f64, f64, [f64; 3], [f64; 3])> = None;
    for t in tris {
        let tri: [[f64; 3]; 3] = t.map(|vi| {
            let v = body.positions[vi];
            [v[0] as f64, v[1] as f64, v[2] as f64]
        });
        let (q, d) = point_triangle_closest(p, tri);
        if best.as_ref().map_or(true, |(bd, _, _, _)| d < *bd) {
            let u = crate::body::sub(tri[1], tri[0]);
            let w = crate::body::sub(tri[2], tri[0]);
            let n = crate::body::cross(u, w);
            let len = crate::body::dot(n, n).sqrt();
            let normal = if len > 0.0 {
                [n[0] / len, n[1] / len, n[2] / len]
            } else {
                [0.0, 0.0, 0.0]
            };
            let side = crate::body::dot(crate::body::sub(p, q), normal);
            let signed = if side < 0.0 { -d } else { d };
            best = Some((d, signed, q, normal));
        }
    }
    best.unwrap_or((f64::MAX, f64::MAX, p, [0.0, 0.0, 0.0]))
}

/// Push `p` out of every shell it violates, along the
/// offending shell's closest-triangle normal, until it
/// holds `target` signed clearance from all three shells
/// (bounded passes; a point the passes cannot settle is
/// left at its last position and the build's own gates
/// judge it).
fn project_to_clearance(body: &BodySurface, shells: &DipShells, p: &mut [f64; 3], target: f64) {
    for _ in 0..6 {
        let mut moved = false;
        for tris in shells.all() {
            let (_, signed, _, normal) = shell_signed(body, tris, *p);
            if signed < target && normal != [0.0, 0.0, 0.0] {
                let push = target - signed;
                *p = [
                    p[0] + normal[0] * push,
                    p[1] + normal[1] * push,
                    p[2] + normal[2] * push,
                ];
                moved = true;
            }
        }
        if !moved {
            break;
        }
    }
}

/// The arm shell's lower envelope in the vertical column
/// (x, z): the bottom of the arm material the dip must pass
/// under at ring height `h` — the bottom of the inside-run
/// covering `h`, else the bottom of the highest inside-run
/// reaching within ARMHOLE_REACH_M below `h`. None when the
/// column carries no arm material near the ring plane.
fn arm_low_y(body: &BodySurface, tris: &[[usize; 3]], x: f64, z: f64, h: f64) -> Option<f64> {
    let mut ys: Vec<f64> = Vec::new();
    for t in tris {
        let v: [[f64; 3]; 3] = t.map(|vi| {
            let p = body.positions[vi];
            [p[0] as f64, p[1] as f64, p[2] as f64]
        });
        // Barycentric coordinates of (x, z) in the
        // triangle's XZ projection.
        let den = (v[1][2] - v[2][2]) * (v[0][0] - v[2][0])
            + (v[2][0] - v[1][0]) * (v[0][2] - v[2][2]);
        if den.abs() < 1e-14 {
            continue;
        }
        let b0 = ((v[1][2] - v[2][2]) * (x - v[2][0]) + (v[2][0] - v[1][0]) * (z - v[2][2])) / den;
        let b1 = ((v[2][2] - v[0][2]) * (x - v[2][0]) + (v[0][0] - v[2][0]) * (z - v[2][2])) / den;
        let b2 = 1.0 - b0 - b1;
        if b0 >= -1e-9 && b1 >= -1e-9 && b2 >= -1e-9 {
            ys.push(b0 * v[0][1] + b1 * v[1][1] + b2 * v[2][1]);
        }
    }
    if ys.len() < 2 {
        return None;
    }
    ys.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    // Inside-runs are consecutive pairs of crossings along
    // the column (the line starts outside the shell).
    let mut below: Option<(f64, f64)> = None; // (top, bottom)
    let mut i = 0;
    while i + 1 < ys.len() {
        let (lo, hi) = (ys[i], ys[i + 1]);
        if lo <= h && h <= hi {
            return Some(lo);
        }
        if hi < h && hi > h - ARMHOLE_REACH_M && below.map_or(true, |(t, _)| hi > t) {
            below = Some((hi, lo));
        }
        i += 2;
    }
    below.map(|(_, lo)| lo)
}

/// Map chord joins (pairs of consecutive loop points) into
/// resampled-ring index spans: for each join, the ring
/// indices (k0, k1) bracketing it — k0 sits on the arc
/// before the join, k1 on the arc after it, and the indices
/// strictly between them are the join's own resampled
/// points. Only side joins (running front-to-back,
/// |dv| > |du|) qualify: the armhole exists at the body's
/// sides.
fn join_spans(loop2d: &[[f64; 2]], joins: &[([f64; 2], [f64; 2])], n: usize) -> Vec<(usize, usize)> {
    let ordered = ring_walk_order(loop2d);
    let m = ordered.len();
    let mut cum = vec![0.0f64; m + 1];
    for i in 0..m {
        cum[i + 1] = cum[i] + crate::body::dist(ordered[i], ordered[(i + 1) % m]);
    }
    let total = cum[m];
    let mut spans = Vec::new();
    for &(p, q) in joins {
        if (q[1] - p[1]).abs() <= (q[0] - p[0]).abs() {
            continue;
        }
        let mut found = None;
        for j in 0..m {
            let (a, b) = (ordered[j], ordered[(j + 1) % m]);
            if (a == p && b == q) || (a == q && b == p) {
                found = Some(j);
                break;
            }
        }
        let Some(j) = found else { continue };
        let (s0, s1) = (cum[j], cum[j + 1]);
        let k0 = ((s0 * n as f64) / total).floor() as usize;
        let k1 = ((s1 * n as f64) / total).ceil() as usize;
        if k0 < k1 && k1 < n && k1 - k0 >= 2 {
            spans.push((k0, k1));
        }
    }
    spans
}

/// Vertical-ray parity: is `p` strictly inside the shell?
/// Crossings of the shell along the vertical line through
/// (p.x, p.z) are collected; the point is inside when an
/// odd number of crossings lie below it. This is the
/// inside test the closest-triangle sign cannot give in
/// the armpit crease (L-206's lesson, applied in reverse).
fn column_inside(body: &BodySurface, tris: &[[usize; 3]], p: [f64; 3]) -> bool {
    let mut below = 0usize;
    for t in tris {
        let v: [[f64; 3]; 3] = t.map(|vi| {
            let q = body.positions[vi];
            [q[0] as f64, q[1] as f64, q[2] as f64]
        });
        let den = (v[1][2] - v[2][2]) * (v[0][0] - v[2][0])
            + (v[2][0] - v[1][0]) * (v[0][2] - v[2][2]);
        if den.abs() < 1e-14 {
            continue;
        }
        let b0 = ((v[1][2] - v[2][2]) * (p[0] - v[2][0]) + (v[2][0] - v[1][0]) * (p[2] - v[2][2]))
            / den;
        let b1 = ((v[2][2] - v[0][2]) * (p[0] - v[2][0]) + (v[0][0] - v[2][0]) * (p[2] - v[2][2]))
            / den;
        let b2 = 1.0 - b0 - b1;
        if b0 >= -1e-9 && b1 >= -1e-9 && b2 >= -1e-9 {
            let y = b0 * v[0][1] + b1 * v[1][1] + b2 * v[2][1];
            if y < p[1] {
                below += 1;
            }
        }
    }
    below % 2 == 1
}

/// Replace the resampled points inside each join span with
/// an armhole dip (see the stage comment above). The dip's
/// depth profile is the lowest of three lines: the ring
/// plane, the bind-pose arm envelope less clearance, and a
/// floor cap — `floor_y + (h - floor_y) * |2t - 1|^4` — a
/// wide flat bottom at the armhole floor with the rises
/// held down toward the ends, because the arm's swept
/// underside reaches the floor across the front and middle
/// of the span, not only at its centre. Returns the number
/// of points replaced.
fn apply_armhole_dips(
    points: &mut Vec<[f64; 3]>,
    spans: &[(usize, usize)],
    body: &BodySurface,
    shells: &DipShells,
    h: f64,
    floor_y: f64,
) -> usize {
    let mut dipped = 0usize;
    for &(k0, k1) in spans {
        let a = points[k0];
        let b = points[k1];
        let side = if a[0] + b[0] >= 0.0 { 1.0 } else { -1.0 };
        let arm = shells.arm(side);
        let steps = k1 - k0;
        for j in 1..steps {
            let t = j as f64 / steps as f64;
            let x = a[0] + (b[0] - a[0]) * t
                + side * ARMHOLE_BULGE_M * (std::f64::consts::PI * t).sin();
            let z = a[2] + (b[2] - a[2]) * t;
            let y_plane = a[1] + (b[1] - a[1]) * t;
            let cap = floor_y + (h - floor_y) * (2.0 * t - 1.0).abs().powi(4);
            let mut y = match arm_low_y(body, arm, x, z, h) {
                Some(low) => (low - ARMHOLE_CLEAR_M).min(y_plane),
                None => y_plane,
            };
            y = y.min(cap);
            if y < h - ARMHOLE_MAX_DROP_M {
                y = h - ARMHOLE_MAX_DROP_M;
            }
            let mut p = [x, y, z];
            project_to_clearance(body, shells, &mut p, ARMHOLE_CLEAR_M);
            // Parity fallback (torso only): a point the
            // normal pushes left inside the torso (the
            // crease case — signed distance is a local
            // measure and can read clear inside a concave
            // solid) walks radially outward until the
            // vertical-ray parity says it is truly outside,
            // then re-projects to restore the clearance.
            // The arm shells are excluded: their parts are
            // open at the root, so column parity is not a
            // sound inside test for them (iteration 2 let
            // the arm walk push dip verts ~36 mm out beside
            // the arm, where they took arm weights and swung
            // with the arm in pose — census bbox drift
            // 8.3 mm; the torso walk alone exits at the
            // torso's side surface).
            if column_inside(body, &shells.torso, p) {
                let mut guard = 0;
                while column_inside(body, &shells.torso, p) && guard < 20 {
                    let len = (p[0] * p[0] + p[2] * p[2]).sqrt().max(1e-6);
                    p[0] += p[0] / len * 0.001;
                    p[2] += p[2] / len * 0.001;
                    guard += 1;
                }
                project_to_clearance(body, shells, &mut p, ARMHOLE_CLEAR_M);
            }
            points[k0 + j] = p;
            dipped += 1;
        }
    }
    dipped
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
                let mut panel = json!({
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
                    "budget_class": p.budget_class,
                    "rings": p.rings.iter().map(|r| {
                        let mut ring = json!({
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
                        });
                        if r.armhole {
                            // The dip leaves the ring plane;
                            // carry the true 3D points so a
                            // draft read back for lofting
                            // keeps the armhole.
                            ring["points_3d"] = json!(r.points);
                        }
                        ring
                    }).collect::<Vec<_>>(),
                });
                if let Some(s) = &p.state {
                    panel["state"] = json!(s);
                }
                if let Some(v) = &p.variant_of {
                    panel["variant_of"] = json!(v);
                }
                panel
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
                    Some("armhole") => Closure::Armhole,
                    _ => Closure::Single,
                };
                // A dipped ring carries its true 3D points;
                // they govern over the planar projection.
                let points_3d: Option<Vec<[f64; 3]>> = r
                    .get("points_3d")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .map(|pt| {
                                let a = pt.as_array().unwrap();
                                [
                                    a[0].as_f64().unwrap_or(0.0),
                                    a[1].as_f64().unwrap_or(0.0),
                                    a[2].as_f64().unwrap_or(0.0),
                                ]
                            })
                            .collect()
                    });
                let armhole = points_3d.is_some();
                let points = points_3d.unwrap_or_else(|| {
                    points_uv.iter().map(|pt| frame.to_3d(*pt)).collect()
                });
                rings.push(DraftRing {
                    frame,
                    points,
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
                    armhole,
                });
            }
            let p_kind: &'static str = if p.get("kind").and_then(Value::as_str) == Some("arc") {
                "arc"
            } else {
                "wrap"
            };
            let p_classes: Vec<usize> = p
                .get("classes")
                .and_then(Value::as_array)
                .map(|a| {
                    a.iter()
                        .filter_map(Value::as_u64)
                        .map(|v| v as usize)
                        .collect()
                })
                .unwrap_or_default();
            let p_sleeve = p.get("sleeve").and_then(Value::as_bool).unwrap_or(false);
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
                kind: p_kind,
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
                classes: p_classes.clone(),
                aspect_rad: p.get("aspect_rad").and_then(Value::as_f64),
                target_m: getf("target_m")?,
                rings,
                sleeve: p_sleeve,
                // Recomputed by the same pure function the
                // drafter used, so a read-back draft carries
                // the identical class (a `budget_class`
                // field in the document is informational).
                budget_class: budget_class(p_kind, p_sleeve, &p_classes),
                state: p
                    .get("state")
                    .and_then(Value::as_str)
                    .map(|s| s.to_string()),
                variant_of: p
                    .get("variant_of")
                    .and_then(Value::as_str)
                    .map(|s| s.to_string()),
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

#[cfg(test)]
mod budget_class_tests {
    use super::*;

    #[test]
    fn budget_classes_follow_kind_region_and_sleeve() {
        assert_eq!(budget_class("wrap", true, &[CLASS_ARM_L]), "sleeve");
        assert_eq!(budget_class("arc", false, &[CLASS_TORSO]), "arc");
        assert_eq!(
            budget_class("wrap", false, &[CLASS_TORSO, CLASS_LEG_L]),
            "drape"
        );
        assert_eq!(
            budget_class("wrap", false, &[CLASS_TORSO, CLASS_LEG_R]),
            "drape"
        );
        assert_eq!(budget_class("wrap", false, &[CLASS_TORSO]), "torso");
        // Sleeve wins over every other signal.
        assert_eq!(budget_class("arc", true, &[CLASS_LEG_L]), "sleeve");
    }

    #[test]
    fn constants_budgets_resolve_by_class_with_flat_fallback() {
        let constants = crate::inputs::load_constants().unwrap();
        assert_eq!(constants.ring_budget("torso"), 256);
        assert_eq!(constants.ring_budget("drape"), 256);
        assert_eq!(constants.ring_budget("sleeve"), 128);
        assert_eq!(constants.ring_budget("arc"), 128);
        assert_eq!(
            constants.ring_budget("no-such-class"),
            constants.ring_vertices
        );
    }
}
