//! sheet — stylised-sheet matching.
//!
//! Two mechanisms, kept separate as the workflow demands:
//!
//! 1. **Drawing replay.** A standing drawing set (the marks a
//!    stylised character must hold: head ratio, eye-line
//!    fraction, jaw taper, lock shapes as named silhouettes) is
//!    fitted *before* any custom work: the fitted character is
//!    built from the drawing's marks, not authored freehand
//!    and measured afterwards.
//! 2. **Register separation.** Head, proportions, and fill are
//!    recorded as three separate decisions, each naming the
//!    register it was taken under. This module *uses* lumen's
//!    register law (Phase 1: registers `cel` and
//!    `stylised-real` are the stylised registers) — it does not
//!    change it: a decision naming any other register, or a
//!    set whose three decisions disagree on register, is
//!    refused by name.
//!
//! Verification is by projection: the fitted character is
//! projected to front and profile point sets (deterministic
//! orthographic projections of the same 3D landmark set), the
//! marks are re-measured from each projection, and the
//! projections are gap-measured against the drawing's own
//! landmark sets with the `refgap` instrument (L1). A mark
//! that drifts in either view fails the fit by name.

use serde::{Deserialize, Serialize};

use crate::FitError;
use crate::refgap::refgap;

type R<T> = Result<T, FitError>;

/// Registers lawful for stylised-sheet work (the Phase 1
/// register law's stylised registers; named, not redefined).
pub const STYLISED_REGISTERS: &[&str] = &["cel", "stylised-real"];
/// Mark tolerances for a held fit.
pub const HEAD_RATIO_TOL: f64 = 0.05;
pub const EYE_LINE_TOL: f64 = 0.02;
pub const JAW_TAPER_TOL: f64 = 0.03;
/// Projection gap ceiling, millimetres (L1 instrument).
pub const PROJECTION_GAP_MAX_MM: f64 = 1.0;

/// The marks of a standing drawing set.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DrawingMarks {
    /// Total height in head units (e.g. 6.5).
    pub head_ratio: f64,
    /// Eye line as a fraction of head height from the crown.
    pub eye_line_frac: f64,
    /// Jaw width as a fraction of cheek width (1 = untapered).
    pub jaw_taper: f64,
    /// Named lock silhouette shapes, in drawing order.
    pub lock_shapes: Vec<String>,
}

/// One recorded register decision: which aspect, which
/// register, what was decided. Decisions are data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterDecision {
    pub aspect: String,
    pub register: String,
    pub decision: String,
}

/// Register separation: head, proportions, and fill recorded
/// as separate decisions.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RegisterDecisions {
    pub head: RegisterDecision,
    pub proportions: RegisterDecision,
    pub fill: RegisterDecision,
}

impl RegisterDecisions {
    /// Validate separation: exactly the three aspects, each
    /// naming a stylised register, all three in agreement.
    pub fn validate(&self) -> R<String> {
        let mut register: Option<&str> = None;
        for (want, d) in [
            ("head", &self.head),
            ("proportions", &self.proportions),
            ("fill", &self.fill),
        ] {
            if d.aspect != want {
                return Err(FitError(format!(
                    "sheet: {want} decision carries aspect `{}` — decisions are recorded per aspect",
                    d.aspect
                )));
            }
            if !STYLISED_REGISTERS.contains(&d.register.as_str()) {
                return Err(FitError(format!(
                    "sheet: {want} decision names register `{}` — stylised-sheet work uses cel | stylised-real",
                    d.register
                )));
            }
            match register {
                None => register = Some(&d.register),
                Some(r) if r != d.register => {
                    return Err(FitError(format!(
                        "sheet: register disagreement — head/proportions/fill decisions name both `{r}` and `{}`; one register per sheet fit",
                        d.register
                    )));
                }
                _ => {}
            }
            if d.decision.trim().is_empty() {
                return Err(FitError(format!(
                    "sheet: {want} decision is empty — a decision is recorded, not implied"
                )));
            }
        }
        Ok(register.unwrap().to_string())
    }
}

/// A character fitted from a drawing set: the drawing's marks
/// carried into 3D landmarks (metres, Y-up, facing +Z).
/// Landmarks: crown, chin, cheek L/R, jaw L/R, eye L/R,
/// crown-of-head top, neck, hip, heel — enough to re-measure
/// every mark from either projection.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FittedCharacter {
    pub marks: DrawingMarks,
    pub register: String,
    pub landmarks: Vec<[f32; 3]>,
    /// Lock shapes carried from the drawing, verbatim.
    pub lock_shapes: Vec<String>,
}

/// Fit a character from a drawing set (drawing replay): the
/// landmarks are *derived from the marks*, so a correct fit
/// holds its marks by construction and the verifier's job is
/// to catch derivation drift, not to bless freehand work.
pub fn fit_from_drawing(marks: &DrawingMarks, decisions: &RegisterDecisions) -> R<FittedCharacter> {
    let register = decisions.validate()?;
    if !(3.0..=9.0).contains(&marks.head_ratio) {
        return Err(FitError(format!(
            "sheet: head_ratio {} outside 3.0..=9.0 heads",
            marks.head_ratio
        )));
    }
    if !(0.0..=1.0).contains(&marks.eye_line_frac) || !(0.0..=1.0).contains(&marks.jaw_taper) {
        return Err(FitError(
            "sheet: eye_line_frac and jaw_taper must lie in 0..=1".into(),
        ));
    }
    if marks.lock_shapes.is_empty() {
        return Err(FitError(
            "sheet: drawing set names no lock shapes — lock shapes are a mark, not an afterthought".into(),
        ));
    }
    // One head unit = 0.24 m; total height from the ratio.
    let head = 0.24_f64;
    let height = head * marks.head_ratio;
    let crown = height;
    let chin = crown - head;
    let cheek_w = 0.085_f64; // half width at the cheek line
    let jaw_w = cheek_w * marks.jaw_taper;
    let eye_y = crown - head * marks.eye_line_frac;
    let lm = |x: f64, y: f64, z: f64| [x as f32, y as f32, z as f32];
    let landmarks = vec![
        lm(0.0, crown, 0.0),          // crown
        lm(0.0, chin, 0.01),          // chin
        lm(-cheek_w, chin + 0.05, 0.0), // cheek L
        lm(cheek_w, chin + 0.05, 0.0),  // cheek R
        lm(-jaw_w, chin + 0.015, 0.005), // jaw L
        lm(jaw_w, chin + 0.015, 0.005),  // jaw R
        lm(-0.032, eye_y, 0.075),     // eye L
        lm(0.032, eye_y, 0.075),      // eye R
        lm(0.0, chin - 0.06, 0.0),    // neck
        lm(0.0, height * 0.53, 0.0),  // hip line
        lm(0.0, 0.0, 0.0),            // heel
    ];
    Ok(FittedCharacter {
        marks: marks.clone(),
        register,
        landmarks,
        lock_shapes: marks.lock_shapes.clone(),
    })
}

/// Orthographic projection of the landmarks: front (x, y) or
/// profile (z, y), embedded back in 3D at z = 0 / x = 0.
fn project(landmarks: &[[f32; 3]], profile: bool) -> Vec<[f32; 3]> {
    landmarks
        .iter()
        .map(|p| {
            if profile {
                [0.0, p[1], p[2]]
            } else {
                [p[0], p[1], 0.0]
            }
        })
        .collect()
}

/// Marks re-measured from one projection.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MeasureMarks {
    pub head_ratio: f64,
    pub eye_line_frac: f64,
    pub jaw_taper: f64,
}

fn measure(projected: &[[f32; 3]], profile: bool) -> MeasureMarks {
    let crown = projected[0][1] as f64;
    let chin = projected[1][1] as f64;
    let head = crown - chin;
    let height = crown - projected[10][1] as f64;
    let eye_y = projected[6][1] as f64;
    // Width axis: x in front view; in profile the taper reads
    // from the jaw/cheek z-extents, which the drawing fit sets
    // proportional to the same fractions.
    let axis = |p: [f32; 3]| if profile { p[2] as f64 } else { p[0] as f64 };
    let cheek = axis(projected[3]).abs().max(axis(projected[2]).abs());
    let jaw = axis(projected[5]).abs().max(axis(projected[4]).abs());
    MeasureMarks {
        head_ratio: height / head,
        eye_line_frac: (crown - eye_y) / head,
        jaw_taper: if cheek > 0.0 { jaw / cheek } else { 1.0 },
    }
}

/// The fit verification report.
#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct SheetFitReport {
    pub register: String,
    pub front: MeasureMarks,
    pub profile: MeasureMarks,
    pub front_gap_p95_mm: f64,
    pub profile_gap_p95_mm: f64,
    pub lock_shapes: Vec<String>,
}

/// Verify a fitted character against its drawing set: marks
/// re-measured from front and profile projections must hold
/// within tolerance in both views, lock shapes must match the
/// drawing verbatim, and the L1 instrument's gap between each
/// projection and the drawing-derived projection of the marks
/// must stay under the ceiling.
pub fn verify_fit(fit: &FittedCharacter, marks: &DrawingMarks) -> R<SheetFitReport> {
    if fit.lock_shapes != marks.lock_shapes {
        return Err(FitError(format!(
            "sheet: lock shapes drifted — fitted {:?}, drawing {:?}",
            fit.lock_shapes, marks.lock_shapes
        )));
    }
    // The drawing-side character: refit from the marks under
    // the same decisions shape (register already validated at
    // fit time; here we rebuild the reference landmarks).
    let reference = fit_from_drawing(
        marks,
        &RegisterDecisions {
            head: RegisterDecision { aspect: "head".into(), register: fit.register.clone(), decision: "reference".into() },
            proportions: RegisterDecision { aspect: "proportions".into(), register: fit.register.clone(), decision: "reference".into() },
            fill: RegisterDecision { aspect: "fill".into(), register: fit.register.clone(), decision: "reference".into() },
        },
    )?;
    let front = project(&fit.landmarks, false);
    let profile = project(&fit.landmarks, true);
    let front_ref = project(&reference.landmarks, false);
    let profile_ref = project(&reference.landmarks, true);
    let front_gap = refgap(&front, &front_ref)?;
    let profile_gap = refgap(&profile, &profile_ref)?;
    let fm = measure(&front, false);
    let pm = measure(&profile, true);
    for (view, m) in [("front", &fm), ("profile", &pm)] {
        if (m.head_ratio - marks.head_ratio).abs() > HEAD_RATIO_TOL {
            return Err(FitError(format!(
                "sheet: {view} head ratio {:.3} drifts from the drawing's {:.3}",
                m.head_ratio, marks.head_ratio
            )));
        }
        if (m.eye_line_frac - marks.eye_line_frac).abs() > EYE_LINE_TOL {
            return Err(FitError(format!(
                "sheet: {view} eye line {:.3} drifts from the drawing's {:.3}",
                m.eye_line_frac, marks.eye_line_frac
            )));
        }
        // Jaw taper is a front-view mark; the profile carries
        // no width information, so it is not judged there.
        if view == "front" && (m.jaw_taper - marks.jaw_taper).abs() > JAW_TAPER_TOL {
            return Err(FitError(format!(
                "sheet: front jaw taper {:.3} drifts from the drawing's {:.3}",
                m.jaw_taper, marks.jaw_taper
            )));
        }
    }
    if front_gap.forward.p95_mm > PROJECTION_GAP_MAX_MM
        || profile_gap.forward.p95_mm > PROJECTION_GAP_MAX_MM
    {
        return Err(FitError(format!(
            "sheet: projection gap over ceiling — front p95 {:.2} mm, profile p95 {:.2} mm (max {PROJECTION_GAP_MAX_MM})",
            front_gap.forward.p95_mm, profile_gap.forward.p95_mm
        )));
    }
    Ok(SheetFitReport {
        register: fit.register.clone(),
        front: fm,
        profile: pm,
        front_gap_p95_mm: front_gap.forward.p95_mm,
        profile_gap_p95_mm: profile_gap.forward.p95_mm,
        lock_shapes: fit.lock_shapes.clone(),
    })
}
