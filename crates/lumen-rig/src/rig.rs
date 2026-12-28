//! The auto-rigger: measured layers → an `estate-rig/1` model.
//! The estate subset of upstream `generateIkiFromLayerSet`
//! (spec §2): a matrix `headDeformer`, one warp grid over the face
//! plate carrying the measured turn/nod shifts as a 2D keyform
//! grid, eyelid-fold blink warps, clipped gaze irises, a mouth warp
//! from the measured dark interior, hair springs/chains, faint-at-
//! rest blush, the declared expression/motion/loop tables, and a
//! lossless shelf-packed atlas embedded as a base64 PNG data URI.
//!
//! Determinism is the claim: roles are processed in a fixed draw
//! order, the atlas packer sorts by role, and no timestamps or
//! hash-map iteration reach the output — the same layer set yields
//! byte-identical model JSON on re-run.

use base64::Engine as _;

use crate::measure::{LayerImage, ROLE_ORDER, measure_layers};
use crate::model::*;
use crate::png::{RgbaImage, encode_png};

/// Atlas padding (upstream `ATLAS_PADDING`).
const ATLAS_PADDING: u32 = 2;
/// Generator labels, written once.
const GENERATOR: &str = "lumen-rig@0.1.0";

fn param_decl(id: &str, name: &str, min: f64, max: f64, default: f64) -> Parameter {
    Parameter {
        id: id.to_string(),
        name: Some(name.to_string()),
        min,
        max,
        default,
    }
}

/// The declared parameter set (upstream's fixed profile, estate
/// subset): every parameter the rig, expressions, motions or loops
/// reference, declared whether or not the layer set uses it.
fn declared_parameters() -> Vec<Parameter> {
    use param as p;
    vec![
        param_decl(
            p::ANGLE_X,
            "Head angle, horizontal degrees.",
            -30.0,
            30.0,
            0.0,
        ),
        param_decl(
            p::ANGLE_Y,
            "Head angle, vertical degrees.",
            -30.0,
            30.0,
            0.0,
        ),
        param_decl(p::ANGLE_Z, "Head tilt / roll degrees.", -30.0, 30.0, 0.0),
        param_decl(
            p::EYE_L_OPEN,
            "Left eye open (0 closed .. 1 open).",
            0.0,
            1.0,
            1.0,
        ),
        param_decl(
            p::EYE_R_OPEN,
            "Right eye open (0 closed .. 1 open).",
            0.0,
            1.0,
            1.0,
        ),
        param_decl(p::EYE_L_SMILE, "Left eye's smile (0 .. 1).", 0.0, 1.0, 0.0),
        param_decl(p::EYE_R_SMILE, "Right eye's smile (0 .. 1).", 0.0, 1.0, 0.0),
        param_decl(
            p::EYE_BALL_X,
            "Eyeball gaze, horizontal (-1 .. 1).",
            -1.0,
            1.0,
            0.0,
        ),
        param_decl(
            p::EYE_BALL_Y,
            "Eyeball gaze, vertical (-1 .. 1).",
            -1.0,
            1.0,
            0.0,
        ),
        param_decl(
            p::MOUTH_OPEN_Y,
            "Mouth open amount for lip-sync (0 closed .. 1 open).",
            0.0,
            1.0,
            0.0,
        ),
        param_decl(
            p::MOUTH_FORM,
            "Mouth form / smile (-1 .. 1).",
            -1.0,
            1.0,
            0.0,
        ),
        param_decl(p::MOUTH_WIDTH, "Mouth width (-1 .. 1).", -1.0, 1.0, 0.0),
        param_decl(p::CHEEK, "Cheek blush strength (0 .. 1).", 0.0, 1.0, 0.0),
        param_decl(
            p::BREATH,
            "Idle breath (0 .. 1), cycled by the host.",
            0.0,
            1.0,
            0.0,
        ),
        param_decl(
            p::BROW_L_Y,
            "Left brow raise/lower (-1 .. 1).",
            -1.0,
            1.0,
            0.0,
        ),
        param_decl(
            p::BROW_R_Y,
            "Right brow raise/lower (-1 .. 1).",
            -1.0,
            1.0,
            0.0,
        ),
        param_decl(p::BROW_L_ANGLE, "Left brow tilt (-1 .. 1).", -1.0, 1.0, 0.0),
        param_decl(
            p::BROW_R_ANGLE,
            "Right brow tilt (-1 .. 1).",
            -1.0,
            1.0,
            0.0,
        ),
        param_decl(
            p::HAIR_SWAY_X,
            "Front hair sway (physics output).",
            -1.0,
            1.0,
            0.0,
        ),
        param_decl(
            p::HAIR_SIDE_WAVE,
            "Side locks' wave (physics chain output).",
            -1.0,
            1.0,
            0.0,
        ),
        param_decl(p::BODY_ANGLE_X, "Body turn, degrees.", -10.0, 10.0, 0.0),
        param_decl(p::BODY_ANGLE_Y, "Body lean, degrees.", -10.0, 10.0, 0.0),
        param_decl(p::BODY_ANGLE_Z, "Body tilt, degrees.", -10.0, 10.0, 0.0),
        param_decl(p::ARM_L, "Left shoulder, degrees.", -30.0, 30.0, 0.0),
        param_decl(p::ARM_R, "Right shoulder, degrees.", -30.0, 30.0, 0.0),
    ]
}

/// A 2x2-cell triangle grid mesh over a part box, with per-vertex
/// UVs into the atlas placement (upstream `gridMesh` shape).
fn grid_mesh(placement: (u32, u32, u32, u32), page: (u32, u32)) -> Mesh {
    let (px, py, pw, ph) = placement;
    let mut vertices = Vec::new();
    let mut uvs = Vec::new();
    for r in 0..3 {
        for c in 0..3 {
            let lx = -0.5 + f64::from(c) * 0.5;
            let ly = 0.5 - f64::from(r) * 0.5;
            vertices.extend_from_slice(&[lx, ly]);
            let u = (f64::from(px) + (lx + 0.5) * f64::from(pw)) / f64::from(page.0);
            let v = (f64::from(py) + (0.5 - ly) * f64::from(ph)) / f64::from(page.1);
            uvs.extend_from_slice(&[u, v]);
        }
    }
    let mut indices = Vec::new();
    for r in 0..2u32 {
        for c in 0..2u32 {
            let a = r * 3 + c;
            let b = a + 1;
            let d = a + 3;
            let e = d + 1;
            indices.extend_from_slice(&[a, d, b, b, d, e]);
        }
    }
    Mesh {
        vertices,
        uvs,
        indices,
    }
}

fn binding(parameter: &str, channel: Channel, from: f64, to: f64) -> Binding {
    Binding {
        parameter: parameter.to_string(),
        channel,
        from,
        to,
    }
}

/// Per-vertex offsets for a 3x3 grid mesh from a vertex function:
/// `f(local_x, local_y) -> (dx, dy)`.
fn offsets_by(f: impl Fn(f64, f64) -> (f64, f64)) -> Vec<f64> {
    let mut out = Vec::with_capacity(18);
    for r in 0..3 {
        for c in 0..3 {
            let lx = -0.5 + f64::from(c) * 0.5;
            let ly = 0.5 - f64::from(r) * 0.5;
            let (dx, dy) = f(lx, ly);
            out.extend_from_slice(&[dx, dy]);
        }
    }
    out
}

fn expr(id: &str, description: &str, params: &[(&str, f64, Option<Blend>)]) -> Expression {
    Expression {
        id: id.to_string(),
        description: description.to_string(),
        fade_in: None,
        fade_out: None,
        parameters: params
            .iter()
            .map(|(p, v, b)| ExpressionParameter {
                parameter: (*p).to_string(),
                value: *v,
                blend: *b,
            })
            .collect(),
    }
}

fn declared_expressions() -> Vec<Expression> {
    use param as p;
    let add = Some(Blend::Add);
    let mul = Some(Blend::Multiply);
    let over = Some(Blend::Overwrite);
    vec![
        expr(
            "smile",
            "A warm closed-mouth smile: mouth form up, eyes smiling, a touch of cheek.",
            &[
                (p::MOUTH_FORM, 0.8, add),
                (p::EYE_L_SMILE, 0.6, add),
                (p::EYE_R_SMILE, 0.6, add),
                (p::CHEEK, 0.3, add),
            ],
        ),
        expr(
            "laugh",
            "An open laughing expression: mouth open, eyes smiling shut-ward, cheeks up.",
            &[
                (p::MOUTH_OPEN_Y, 0.7, over),
                (p::MOUTH_FORM, 0.9, add),
                (p::EYE_L_SMILE, 1.0, add),
                (p::EYE_R_SMILE, 1.0, add),
                (p::CHEEK, 0.5, add),
            ],
        ),
        expr(
            "wink",
            "A wink: the character's left eye closed, a small smile.",
            &[(p::EYE_L_OPEN, 0.0, mul), (p::MOUTH_FORM, 0.4, add)],
        ),
        expr(
            "angry",
            "Angry: brows angled down-in and lowered, mouth form down.",
            &[
                (p::BROW_L_ANGLE, 0.7, add),
                (p::BROW_R_ANGLE, -0.7, add),
                (p::BROW_L_Y, -0.5, add),
                (p::BROW_R_Y, -0.5, add),
                (p::MOUTH_FORM, -0.6, add),
            ],
        ),
        expr(
            "sad",
            "Sad: brows angled up-in and raised, mouth form down, head dipped.",
            &[
                (p::BROW_L_ANGLE, -0.6, add),
                (p::BROW_R_ANGLE, 0.6, add),
                (p::BROW_L_Y, 0.3, add),
                (p::BROW_R_Y, 0.3, add),
                (p::MOUTH_FORM, -0.5, add),
                (p::ANGLE_Y, -4.0, add),
            ],
        ),
        expr(
            "surprised",
            "Surprised: brows raised, mouth open.",
            &[
                (p::BROW_L_Y, 0.9, add),
                (p::BROW_R_Y, 0.9, add),
                (p::MOUTH_OPEN_Y, 0.5, over),
            ],
        ),
        expr(
            "shy",
            "Shy: cheeks full, head tilted, gaze aside, a small smile.",
            &[
                (p::CHEEK, 1.0, add),
                (p::ANGLE_Z, 6.0, add),
                (p::EYE_BALL_X, 0.4, add),
                (p::MOUTH_FORM, 0.3, add),
            ],
        ),
        expr(
            "nervous",
            "Nervous: mouth pursed, gaze darting aside, brows raised.",
            &[
                (p::MOUTH_WIDTH, -0.6, add),
                (p::EYE_BALL_X, -0.5, add),
                (p::BROW_L_Y, 0.4, add),
                (p::BROW_R_Y, 0.4, add),
            ],
        ),
        expr(
            "relieved",
            "Relieved: eyes smiling softly, a gentle smile, head easing up.",
            &[
                (p::EYE_L_SMILE, 0.4, add),
                (p::EYE_R_SMILE, 0.4, add),
                (p::MOUTH_FORM, 0.3, add),
                (p::ANGLE_Y, 3.0, add),
            ],
        ),
        expr(
            "smug",
            "Smug: half-lidded eyes, mouth form and width up on one side.",
            &[
                (p::EYE_L_OPEN, 0.7, mul),
                (p::EYE_R_OPEN, 0.7, mul),
                (p::MOUTH_FORM, 0.5, add),
                (p::MOUTH_WIDTH, 0.4, add),
            ],
        ),
        expr(
            "unimpressed",
            "Unimpressed: half-lidded eyes, brows flat-angled, mouth form slightly down.",
            &[
                (p::EYE_L_OPEN, 0.5, mul),
                (p::EYE_R_OPEN, 0.5, mul),
                (p::BROW_L_ANGLE, 0.3, add),
                (p::BROW_R_ANGLE, -0.3, add),
                (p::MOUTH_FORM, -0.2, add),
            ],
        ),
    ]
}

fn clip(
    description: &str,
    duration: f64,
    fade_in: Option<f64>,
    curves: &[(&str, &[[f64; 2]])],
) -> MotionClip {
    MotionClip {
        description: description.to_string(),
        duration,
        fade_in,
        fade_out: None,
        curves: curves
            .iter()
            .map(|(p, keys)| MotionCurve {
                parameter: (*p).to_string(),
                keys: keys.to_vec(),
                interpolation: None,
            })
            .collect(),
    }
}

fn declared_motions() -> std::collections::BTreeMap<String, Vec<MotionClip>> {
    use param as p;
    let mut m = std::collections::BTreeMap::new();
    m.insert(
        "Nod".to_string(),
        vec![clip(
            "Nods yes: agreement, acknowledgement, understanding.",
            0.9,
            Some(0.1),
            &[(
                p::ANGLE_Y,
                &[[0.0, 0.0], [0.3, -18.0], [0.6, 2.0], [0.9, 0.0]],
            )],
        )],
    );
    m.insert(
        "Shake".to_string(),
        vec![clip(
            "Shakes the head no: disagreement, refusal, disbelief.",
            1.0,
            Some(0.1),
            &[(
                p::ANGLE_X,
                &[
                    [0.0, 0.0],
                    [0.25, -18.0],
                    [0.5, 16.0],
                    [0.75, -8.0],
                    [1.0, 0.0],
                ],
            )],
        )],
    );
    m.insert(
        "Tilt".to_string(),
        vec![clip(
            "Tilts the head to one side and back: curiosity, puzzlement, a question.",
            1.2,
            Some(0.12),
            &[(
                p::ANGLE_Z,
                &[[0.0, 0.0], [0.4, 16.0], [0.8, 16.0], [1.2, 0.0]],
            )],
        )],
    );
    m.insert(
        "Flinch".to_string(),
        vec![clip(
            "Flinches back in a short start, blinking: a sudden scare or jolt.",
            0.6,
            Some(0.05),
            &[
                (
                    p::ANGLE_Y,
                    &[[0.0, 0.0], [0.1, 10.0], [0.3, 6.0], [0.6, 0.0]],
                ),
                (
                    p::EYE_L_OPEN,
                    &[[0.0, 1.0], [0.08, 0.0], [0.2, 1.0], [0.6, 1.0]],
                ),
                (
                    p::EYE_R_OPEN,
                    &[[0.0, 1.0], [0.08, 0.0], [0.2, 1.0], [0.6, 1.0]],
                ),
            ],
        )],
    );
    m.insert(
        "Bounce".to_string(),
        vec![clip(
            "Bounces with excitement: cheering, celebrating, a win or big joy.",
            0.8,
            Some(0.08),
            &[
                (
                    p::BODY_ANGLE_Y,
                    &[[0.0, 0.0], [0.2, -7.0], [0.4, 5.0], [0.6, -7.0], [0.8, 0.0]],
                ),
                (
                    p::ANGLE_Y,
                    &[[0.0, 0.0], [0.2, -5.0], [0.4, 6.0], [0.8, 0.0]],
                ),
            ],
        )],
    );
    m.insert("Droop".to_string(), vec![clip("Droops the head and slumps, then slowly recovers: defeat, disappointment, a deflated sigh.", 1.8, Some(0.25), &[
        (p::ANGLE_Y, &[[0.0, 0.0], [0.5, -20.0], [1.2, -18.0], [1.8, 0.0]]),
        (p::BODY_ANGLE_Y, &[[0.0, 0.0], [0.5, -6.0], [1.8, 0.0]]),
    ])]);
    m.insert(
        "Wink".to_string(),
        vec![clip(
            "Winks the character's left eye once: a knowing aside.",
            0.6,
            Some(0.05),
            &[(
                p::EYE_L_OPEN,
                &[[0.0, 1.0], [0.15, 0.0], [0.45, 0.0], [0.6, 1.0]],
            )],
        )],
    );
    m.insert(
        "Giggle".to_string(),
        vec![clip(
            "A short giggle: head rocking, mouth opening and closing.",
            0.6,
            Some(0.05),
            &[
                (
                    p::ANGLE_Z,
                    &[
                        [0.0, 0.0],
                        [0.15, 4.0],
                        [0.3, -4.0],
                        [0.45, 4.0],
                        [0.6, 0.0],
                    ],
                ),
                (
                    p::MOUTH_OPEN_Y,
                    &[[0.0, 0.0], [0.2, 0.5], [0.4, 0.2], [0.6, 0.0]],
                ),
            ],
        )],
    );
    m.insert(
        "Bow".to_string(),
        vec![clip(
            "Bows the head and upper body: thanks, apology, greeting.",
            1.4,
            Some(0.15),
            &[
                (
                    p::BODY_ANGLE_Y,
                    &[[0.0, 0.0], [0.4, -9.0], [0.9, -9.0], [1.4, 0.0]],
                ),
                (
                    p::ANGLE_Y,
                    &[[0.0, 0.0], [0.4, -12.0], [0.9, -12.0], [1.4, 0.0]],
                ),
            ],
        )],
    );
    m.insert(
        "TurnAway".to_string(),
        vec![clip(
            "Turns the head away and back: refusal, embarrassment, looking elsewhere.",
            1.5,
            Some(0.15),
            &[
                (
                    p::ANGLE_X,
                    &[[0.0, 0.0], [0.4, 26.0], [1.0, 26.0], [1.5, 0.0]],
                ),
                (
                    p::EYE_BALL_X,
                    &[[0.0, 0.0], [0.4, 0.8], [1.0, 0.8], [1.5, 0.0]],
                ),
            ],
        )],
    );
    m
}

fn declared_loops() -> std::collections::BTreeMap<String, Vec<MotionClip>> {
    use param as p;
    let mut m = std::collections::BTreeMap::new();
    m.insert(
        "Listening".to_string(),
        vec![clip(
            "Listening: small nods and a slight attentive tilt, looping.",
            1.6,
            None,
            &[
                (p::ANGLE_Y, &[[0.0, 0.0], [0.8, -6.0], [1.6, 0.0]]),
                (p::ANGLE_Z, &[[0.0, 0.0], [1.6, 2.0]]),
            ],
        )],
    );
    m.insert(
        "Thinking".to_string(),
        vec![clip(
            "Thinking: gaze up and aside, a slow tilt, looping.",
            2.1,
            None,
            &[
                (
                    p::EYE_BALL_X,
                    &[[0.0, 0.0], [0.7, 0.6], [1.4, 0.6], [2.1, 0.0]],
                ),
                (p::EYE_BALL_Y, &[[0.0, 0.0], [0.7, 0.3], [2.1, 0.0]]),
                (p::ANGLE_Z, &[[0.0, 0.0], [2.1, 4.0]]),
            ],
        )],
    );
    m.insert(
        "Swaying".to_string(),
        vec![clip(
            "Swaying gently side to side, looping.",
            3.0,
            None,
            &[
                (
                    p::ANGLE_Z,
                    &[[0.0, 0.0], [1.0, 5.0], [2.0, -5.0], [3.0, 0.0]],
                ),
                (p::ANGLE_X, &[[0.0, 0.0], [3.0, 2.0]]),
            ],
        )],
    );
    m
}

/// Build a rig from a layer set. Every refusal from
/// [`measure_layers`] applies; the built model is validated before
/// it is returned, so a rig this function returns always passes
/// the estate validator.
pub fn build_rig(layers: &[LayerImage], name: &str) -> Result<Model, String> {
    let report = measure_layers(layers)?;
    let (cw, ch) = (report.canvas[0], report.canvas[1]);
    let by_role = |role: &str| layers.iter().find(|l| l.role == role);
    let measure_of = |role: &str| report.layer(role);

    // Atlas: crop each present layer to its grown alpha box, shelf-
    // pack sorted by role (upstream packAtlas order), compose.
    let present: Vec<&str> = ROLE_ORDER
        .iter()
        .copied()
        .filter(|r| by_role(r).is_some())
        .collect();
    let crops: Vec<(&str, crate::measure::Bbox)> = present
        .iter()
        .map(|r| {
            let m = measure_of(r).expect("measured");
            (*r, m.bbox.grown(1, cw, ch))
        })
        .collect();
    let total_area: u64 = crops
        .iter()
        .map(|(_, b)| u64::from(b.w + ATLAS_PADDING) * u64::from(b.h + ATLAS_PADDING))
        .sum();
    let widest = crops
        .iter()
        .map(|(_, b)| b.w + ATLAS_PADDING)
        .max()
        .unwrap_or(1);
    let target = ((total_area as f64).sqrt().ceil() as u32)
        .max(widest)
        .max(1);
    let mut placements: Vec<(&str, crate::measure::Bbox, (u32, u32))> = Vec::new();
    let (mut sx, mut sy, mut shelf_h) = (0u32, 0u32, 0u32);
    for (role, crop) in &crops {
        let (pw, ph) = (crop.w + ATLAS_PADDING, crop.h + ATLAS_PADDING);
        if sx > 0 && sx + pw > target {
            sy += shelf_h;
            sx = 0;
            shelf_h = 0;
        }
        placements.push((*role, *crop, (sx, sy)));
        sx += pw;
        shelf_h = shelf_h.max(ph);
    }
    let page_w = placements
        .iter()
        .map(|(_, b, (x, _))| x + b.w + ATLAS_PADDING)
        .max()
        .unwrap_or(1);
    let page_h = placements
        .iter()
        .map(|(_, b, (_, y))| y + b.h + ATLAS_PADDING)
        .max()
        .unwrap_or(1);
    let mut page = RgbaImage::new(page_w, page_h);
    for (role, crop, (px, py)) in &placements {
        let src = &by_role(role).expect("layer").image;
        for y in 0..crop.h {
            for x in 0..crop.w {
                let s = src.pixel(crop.x + x, crop.y + y);
                page.set_pixel(px + x, py + y, s);
            }
        }
    }
    let page_png = encode_png(&page)?;
    let texture_uri = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(&page_png)
    );
    let placement_of = |role: &str| -> (crate::measure::Bbox, (u32, u32)) {
        let (_, crop, at) = placements
            .iter()
            .find(|(r, _, _)| *r == role)
            .expect("placed");
        (*crop, *at)
    };

    // Deformers: headDeformer (matrix, pivot at the face centre)
    // and faceWarp (warp grid over the face plate, parented to it).
    let face = measure_of("face").expect("required");
    let (fcx, fcy) = face.bbox.centre();
    let face_centre_model = (fcx - f64::from(cw) / 2.0, f64::from(ch) / 2.0 - fcy);
    let pad_x = f64::from(face.bbox.w) * 0.1 + 4.0;
    let pad_y = f64::from(face.bbox.h) * 0.1 + 4.0;
    let gx0 = f64::from(face.bbox.x) - pad_x - f64::from(cw) / 2.0;
    let gx1 = f64::from(face.bbox.right()) + pad_x - f64::from(cw) / 2.0;
    let gy1 = f64::from(ch) / 2.0 - (f64::from(face.bbox.y) - pad_y);
    let gy0 = f64::from(ch) / 2.0 - (f64::from(face.bbox.bottom()) + pad_y);
    let mut grid_points = Vec::new();
    for r in 0..3 {
        for c in 0..3 {
            let x = gx0 + (gx1 - gx0) * f64::from(c) / 2.0;
            let y = gy1 - (gy1 - gy0) * f64::from(r) / 2.0;
            grid_points.extend_from_slice(&[x, y]);
        }
    }
    // 2D keyforms: at AngleX ±30 the grid shifts by the measured
    // turn shift (edge columns at 0.6 weight), at AngleY ±30 by
    // the nod shift; cell (i, j) at j * valuesX.len + i.
    let col_w = [0.6, 1.0, 0.6];
    let row_w = [0.6, 1.0, 0.6];
    let mut keyforms2d = Vec::new();
    for vy in [-30.0, 0.0, 30.0] {
        for vx in [-30.0, 0.0, 30.0] {
            let mut offsets = Vec::with_capacity(18);
            for &wy in &row_w {
                for &wx in &col_w {
                    let dx = if vx > 0.0 {
                        report.turn_shift_x * wx
                    } else if vx < 0.0 {
                        -report.turn_shift_x * wx
                    } else {
                        0.0
                    };
                    let dy = if vy > 0.0 {
                        report.turn_shift_y * wy
                    } else if vy < 0.0 {
                        -report.turn_shift_y * wy
                    } else {
                        0.0
                    };
                    offsets.extend_from_slice(&[dx, dy]);
                }
            }
            keyforms2d.push(Grid2dKeyform { offsets });
        }
    }
    let deformers = vec![
        Deformer {
            kind: None,
            id: "headDeformer".to_string(),
            parent: None,
            pivot: Some(Point {
                x: face_centre_model.0,
                y: face_centre_model.1,
            }),
            transform: None,
            bindings: vec![
                binding(param::ANGLE_Z, Channel::Rotate, -30.0, 30.0),
                binding(param::BREATH, Channel::TranslateY, 0.0, 1.5),
            ],
            grid: None,
            warps: vec![],
            warp2d: None,
        },
        Deformer {
            kind: Some("warp".to_string()),
            id: "faceWarp".to_string(),
            parent: Some("headDeformer".to_string()),
            pivot: None,
            transform: None,
            bindings: vec![],
            grid: Some(WarpGrid {
                cols: 2,
                rows: 2,
                points: grid_points,
            }),
            warps: vec![],
            warp2d: Some(Warp2d {
                parameter: param::ANGLE_X.to_string(),
                parameter_y: param::ANGLE_Y.to_string(),
                values_x: vec![-30.0, 0.0, 30.0],
                values_y: vec![-30.0, 0.0, 30.0],
                keyforms2d,
            }),
        },
    ];

    // Parts, back to front in ROLE_ORDER.
    let mouth_open_local = {
        let dark_h = report.mouth_dark.map(|d| d[0]).unwrap_or(0);
        let mouth_h = measure_of("mouth")
            .or_else(|| measure_of("mouth_inner"))
            .map(|m| m.bbox.h)
            .unwrap_or(1);
        (f64::from(dark_h) / f64::from(mouth_h)).clamp(0.1, 0.8)
    };
    let mut parts: Vec<Part> = Vec::new();
    for (idx, role) in present.iter().enumerate() {
        let m = measure_of(role).expect("measured");
        let (crop, (px, py)) = placement_of(role);
        let (ccx, ccy) = crop.centre();
        let mut part = Part {
            id: (*role).to_string(),
            color: [1.0, 1.0, 1.0, 1.0],
            width: f64::from(crop.w),
            height: f64::from(crop.h),
            transform: Transform {
                x: ccx - f64::from(cw) / 2.0,
                y: f64::from(ch) / 2.0 - ccy,
                rotation: None,
                scale_x: None,
                scale_y: None,
                opacity: None,
            },
            order: (idx * 10) as i64,
            bindings: vec![],
            texture: Some(PartTexture {
                index: 0,
                uv: UvRect {
                    x: f64::from(px) / f64::from(page_w),
                    y: f64::from(py) / f64::from(page_h),
                    width: f64::from(crop.w) / f64::from(page_w),
                    height: f64::from(crop.h) / f64::from(page_h),
                },
            }),
            deformer: None,
            mesh: Some(grid_mesh((px, py, crop.w, crop.h), (page_w, page_h))),
            warps: vec![],
            warp2d: None,
            warps2d: vec![],
            clip: None,
            occlusion: None,
        };
        match *role {
            "face" | "blush_L" | "blush_R" | "nose" | "mouth" | "mouth_inner" | "lip_lower"
            | "lip_upper" | "eye_L" | "eye_R" | "iris_L" | "iris_R" | "lash_L" | "lash_R"
            | "brow_L" | "brow_R" => {
                part.deformer = Some("faceWarp".to_string());
            }
            "hair_back" | "hair_front" | "hair_side_L" | "hair_side_R" => {
                part.deformer = Some("headDeformer".to_string());
            }
            _ => {}
        }
        match *role {
            "eye_L" | "eye_R" | "lash_L" | "lash_R" => {
                // Eyelid fold: at open = 0 the top row folds down by
                // the measured eye height (local units: the fold
                // spans the part's own height).
                let open_param = if role.ends_with('L') {
                    param::EYE_L_OPEN
                } else {
                    param::EYE_R_OPEN
                };
                part.warps.push(Warp {
                    parameter: open_param.to_string(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: offsets_by(|_, ly| {
                                if ly > 0.25 {
                                    (0.0, -0.85)
                                } else if ly > -0.25 {
                                    (0.0, -0.4)
                                } else {
                                    (0.0, 0.05)
                                }
                            }),
                        },
                        Keyform {
                            value: 1.0,
                            offsets: vec![0.0; 18],
                        },
                    ],
                });
            }
            "iris_L" | "iris_R" => {
                let side = if role.ends_with('L') { "L" } else { "R" };
                let eye = measure_of(&format!("eye_{side}")).expect("required");
                part.clip = Some(Clip {
                    masks: vec![format!("eye_{side}")],
                });
                let gx = ((f64::from(eye.bbox.w) - f64::from(m.bbox.w)) / 2.0).max(0.0);
                let gy = ((f64::from(eye.bbox.h) - f64::from(m.bbox.h)) / 2.0).max(0.0);
                part.bindings
                    .push(binding(param::EYE_BALL_X, Channel::TranslateX, -gx, gx));
                part.bindings
                    .push(binding(param::EYE_BALL_Y, Channel::TranslateY, -gy, gy));
            }
            "mouth" => {
                part.warps.push(Warp {
                    parameter: param::MOUTH_OPEN_Y.to_string(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: vec![0.0; 18],
                        },
                        Keyform {
                            value: 1.0,
                            offsets: offsets_by(|_, ly| {
                                if ly < -0.25 {
                                    (0.0, -mouth_open_local)
                                } else if ly > 0.25 {
                                    (0.0, 0.1)
                                } else {
                                    (0.0, 0.0)
                                }
                            }),
                        },
                    ],
                });
                part.warps.push(Warp {
                    parameter: param::MOUTH_FORM.to_string(),
                    keyforms: vec![
                        Keyform {
                            value: -1.0,
                            offsets: offsets_by(|lx, ly| {
                                if ly < 0.25 && lx.abs() > 0.25 {
                                    (0.0, -0.15)
                                } else {
                                    (0.0, 0.0)
                                }
                            }),
                        },
                        Keyform {
                            value: 0.0,
                            offsets: vec![0.0; 18],
                        },
                        Keyform {
                            value: 1.0,
                            offsets: offsets_by(|lx, ly| {
                                if ly < 0.25 && lx.abs() > 0.25 {
                                    (0.0, 0.15)
                                } else {
                                    (0.0, 0.0)
                                }
                            }),
                        },
                    ],
                });
            }
            "lip_lower" | "lip_upper" | "mouth_inner" => {
                // The lip set folds open instead of crossfading.
                let dir = if *role == "lip_upper" { 1.0 } else { -1.0 };
                part.warps.push(Warp {
                    parameter: param::MOUTH_OPEN_Y.to_string(),
                    keyforms: vec![
                        Keyform {
                            value: 0.0,
                            offsets: vec![0.0; 18],
                        },
                        Keyform {
                            value: 1.0,
                            offsets: offsets_by(|_, ly| {
                                let edge = if dir > 0.0 { ly > 0.25 } else { ly < -0.25 };
                                if edge {
                                    (0.0, dir * mouth_open_local)
                                } else {
                                    (0.0, 0.0)
                                }
                            }),
                        },
                    ],
                });
            }
            "brow_L" => {
                part.bindings
                    .push(binding(param::BROW_L_Y, Channel::TranslateY, -3.0, 3.0))
            }
            "brow_R" => {
                part.bindings
                    .push(binding(param::BROW_R_Y, Channel::TranslateY, -3.0, 3.0))
            }
            "blush_L" | "blush_R" => {
                part.bindings
                    .push(binding(param::CHEEK, Channel::Opacity, 0.2, 1.0))
            }
            "body" => {
                part.bindings
                    .push(binding(param::BREATH, Channel::TranslateY, 0.0, 2.0));
                part.bindings
                    .push(binding(param::BODY_ANGLE_Z, Channel::Rotate, -10.0, 10.0));
                part.bindings
                    .push(binding(param::BODY_ANGLE_X, Channel::TranslateX, -4.0, 4.0));
            }
            "arm_L" => part
                .bindings
                .push(binding(param::ARM_L, Channel::Rotate, -30.0, 30.0)),
            "arm_R" => part
                .bindings
                .push(binding(param::ARM_R, Channel::Rotate, -30.0, 30.0)),
            "hair_front" => {
                part.bindings
                    .push(binding(param::HAIR_SWAY_X, Channel::TranslateX, -6.0, 6.0))
            }
            "hair_side_L" | "hair_side_R" => {
                part.bindings
                    .push(binding(param::HAIR_SIDE_WAVE, Channel::Rotate, -5.0, 5.0))
            }
            _ => {}
        }
        parts.push(part);
    }

    // Hair physics: a lag spring on the front hair; a chain on the
    // side locks where the layers support them.
    let mut physics = Vec::new();
    if by_role("hair_front").is_some() {
        physics.push(Physics {
            id: "hairFrontSway".to_string(),
            input: Some(PhysicsInput {
                parameter: param::ANGLE_X.to_string(),
                weight: 1.0,
                mode: Some(PhysicsMode::Lag),
            }),
            inputs: None,
            output: PhysicsOutput {
                parameter: param::HAIR_SWAY_X.to_string(),
                scale: 0.6,
            },
            mass: 1.0,
            stiffness: 6.0,
            damping: 1.1,
        });
    }
    let mut physics_chains = Vec::new();
    if by_role("hair_side_L").is_some() || by_role("hair_side_R").is_some() {
        physics_chains.push(PhysicsChain {
            id: "hairSideChain".to_string(),
            anchor_deformer: "headDeformer".to_string(),
            gravity: Gravity {
                angle: -90.0,
                strength: 1.0,
            },
            segments: vec![ChainSegment {
                output: PhysicsOutput {
                    parameter: param::HAIR_SIDE_WAVE.to_string(),
                    scale: 1.0,
                },
                rest_angle: None,
                mass: 0.6,
                stiffness: 4.0,
                damping: 0.8,
            }],
        });
    }

    let model = Model {
        format: FORMAT.to_string(),
        version: VERSION,
        name: name.to_string(),
        generator: Some(Generator {
            tool: GENERATOR.to_string(),
            rigger: Some(GENERATOR.to_string()),
            plugin: None,
        }),
        canvas: Canvas {
            width: f64::from(cw),
            height: f64::from(ch),
        },
        parameters: declared_parameters(),
        textures: vec![Texture {
            source: texture_uri,
        }],
        parts,
        deformers,
        physics,
        physics_chains,
        expressions: declared_expressions(),
        motions: declared_motions(),
        loops: declared_loops(),
    };
    validate(&model)?;
    Ok(model)
}
