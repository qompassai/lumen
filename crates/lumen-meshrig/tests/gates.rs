//! Gate tests for the mesh-rig crate: planted fixtures whose
//! expected values are hand-computed from the documented
//! formulas (written out literally in the tests), round-trips,
//! determinism, and the adversarial half — every refusal by name,
//! never a panic.

use lumen_meshrig::error::RigError;
use lumen_meshrig::estimate::{Landmarks, complete_lids, estimate};
use lumen_meshrig::eval::{Params, StrandSim, accessory_skeleton, evaluate, mouth_line, resample4};
use lumen_meshrig::iki::{
    decls_from_estate_doc, estate_parameter_decls, estate_values_from_params, params_from_estate,
};
use lumen_meshrig::mesh::{Layer, LayeredMesh};
use lumen_meshrig::params::{estate_to_mesh, mesh_to_estate};
use lumen_meshrig::rig::{Completeness, Point as MeshPoint, Rig, sample_lid_curves};
use serde_json::{Value, json};

fn ellipse_polygon(cx: f64, cy: f64, rx: f64, ry: f64) -> Value {
    let pts: Vec<Value> = (0..16)
        .map(|i| {
            let t = std::f64::consts::TAU * (i as f64) / 16.0;
            json!([cx + rx * t.cos(), cy + ry * t.sin()])
        })
        .collect();
    Value::Array(pts)
}

fn lid_curves(cy: f64, half_h: f64) -> (Vec<f64>, Vec<f64>) {
    let mut top = Vec::new();
    let mut bot = Vec::new();
    for i in 0..24 {
        let t = (i as f64) / 23.0;
        let s = (std::f64::consts::PI * t).sin();
        top.push(cy - half_h * s);
        bot.push(cy + half_h * s);
    }
    (top, bot)
}

/// The planted fixture rig: a 400x400 face with round-number
/// geometry, one strand, one accessory, a hand, and a `cloth`
/// group this crate preserves but does not evaluate.
fn fixture_json() -> String {
    let (top_l, bot_l) = lid_curves(150.0, 12.0);
    let (top_r, bot_r) = lid_curves(150.0, 12.0);
    let doc = json!({
        "version": 1,
        "image": {"width": 400, "height": 400},
        "head": {"cx": 200, "cy": 150, "rx": 110, "ry": 130, "shiftX": 40, "shiftY": 24,
                 "pivotX": 200, "pivotY": 290, "maxRoll": 0.15,
                 "weightBand": [260, 340], "turnBand": [280, 380]},
        "body": {"pivotX": 200, "pivotY": 520, "maxRoll": 0.035,
                 "breathBand": [300, 400], "rollBand": [280, 400],
                 "chest": {"cx": 200, "cy": 330, "rx": 90, "ry": 60},
                 "shoulders": [{"cx": 110, "cy": 300, "rx": 50, "ry": 30},
                               {"cx": 290, "cy": 300, "rx": 50, "ry": 30}]},
        "face": {
            "nose": {"cx": 200, "cy": 190, "rx": 20, "ry": 16},
            "mouth": {"cx": 200, "cy": 230, "rx": 30, "ry": 14},
            "eyeA": {"cx": 150, "cy": 150, "rx": 34, "ry": 20},
            "eyeB": {"cx": 250, "cy": 150, "rx": 34, "ry": 20},
            "earL": {"cx": 95, "cy": 160, "rx": 14, "ry": 26},
            "earR": {"cx": 305, "cy": 160, "rx": 14, "ry": 26},
            "brow": {"cx": 200, "cy": 118, "rx": 80, "ry": 12, "band": [126, 140]},
            "jaw": {"cx": 200, "cy": 252, "rx": 55, "ry": 26, "band": [238, 262]}
        },
        "buns": {"bunL": {"cx": 120, "cy": 60, "rx": 40, "ry": 44},
                 "bunR": {"cx": 280, "cy": 60, "rx": 40, "ry": 44}},
        "eyes": [
            {"opening": ellipse_polygon(150.0, 150.0, 25.0, 12.0),
             "roi": ellipse_polygon(150.0, 150.0, 38.0, 24.0),
             "x0": 125, "x1": 175, "top": top_l, "bot": bot_l},
            {"opening": ellipse_polygon(250.0, 150.0, 25.0, 12.0),
             "roi": ellipse_polygon(250.0, 150.0, 38.0, 24.0),
             "x0": 225, "x1": 275, "top": top_r, "bot": bot_r}
        ],
        "mouth": {"cx": 200, "cy": 230, "angle": 0, "halfLen": 30, "bow": 4,
                  "area": {"cx": 200, "cy": 232, "rx": 40, "ry": 18, "angle": 0}},
        "cheeks": [[140, 215], [260, 215]],
        "strands": [{"name": "bang", "nodes": [[170, 40], [165, 80], [160, 120], [158, 160]],
                     "sigma": 16, "k": 1, "max": 8}],
        "accessories": [{"name": "tassel_r", "pivot": [330, 180], "tip": [338, 260],
                         "split": 0.4, "box": [318, 170, 352, 268],
                         "color": {"redness": 0.35, "minRed": 120}}],
        "hand": {"outline": [[300, 300], [340, 300], [340, 340], [300, 340]],
                 "jaw": [[300, 320], [340, 320]], "jawRange": [300, 340],
                 "background": [[300, 340], [340, 340], [320, 380]],
                 "elbow": [360, 380], "wrist": [330, 330], "knuckle": [315, 315],
                 "contact": [310, 300], "forearmShare": 0.3,
                 "armBand": [300, 340], "wristBand": [300, 340], "handBand": [300, 340],
                 "fingerXBand": [300, 340], "fingerYBand": [300, 340], "pinBand": [300, 340]},
        "mesh": {"baseCell": 50, "fine": {"x0": 90, "x1": 310, "y0": 20, "y1": 300, "cell": 25},
                 "handCell": 9, "tasselCell": 6, "eyeBallCell": 4, "eyeCell": 3, "spriteCell": 4},
        "view": {"padTop": 0, "padSide": 0, "gazeCenter": [200, 150], "irisTravel": 8},
        "cloth": [{"name": "skirt", "note": "preserved-not-evaluated"}]
    });
    doc.to_string()
}

fn fixture() -> Rig {
    Rig::load(&fixture_json(), Completeness::Complete).expect("fixture rig must validate")
}

fn approx(a: f64, b: f64, tol: f64) -> bool {
    (a - b).abs() <= tol
}

#[test]
fn round_trip_is_lossless() {
    let rig = fixture();
    // The preserved-but-not-evaluated group survives.
    assert!(rig.extra.contains_key("cloth"));
    let text = rig.to_json().unwrap();
    let back = Rig::load(&text, Completeness::Complete).unwrap();
    assert_eq!(rig, back);
    assert_eq!(text, back.to_json().unwrap());
}

#[test]
fn mesh_decomposition_counts() {
    let rig = fixture();
    let mesh = LayeredMesh::build(&rig);
    let names: Vec<&str> = mesh.layers.iter().map(|l| l.name.as_str()).collect();
    assert_eq!(
        names,
        [
            "base",
            "eyeBallL",
            "eyeLidL",
            "eyeBallR",
            "eyeLidR",
            "tassel:tassel_r",
            "hand"
        ]
    );
    // Base: xs = 9 coarse + 10 fine-only = 19; ys = 9 + 13 fine
    // values - 1 shared (y=300) = 21.
    let base = mesh.layer("base").unwrap();
    assert_eq!(base.vertices.len(), 19 * 21);
    assert_eq!(base.indices.len(), 18 * 20 * 6);
    // Eyeball L: bbox [125,138]-[175,162], cell 4 -> 14 x 7.
    assert_eq!(mesh.layer("eyeBallL").unwrap().vertices.len(), 14 * 7);
    // Hand: bbox 40x40 at cell 9 -> 6 x 6.
    assert_eq!(mesh.layer("hand").unwrap().vertices.len(), 36);
    // Determinism.
    assert_eq!(mesh, LayeredMesh::build(&rig));
}

#[test]
fn neutral_pose_is_identity() {
    let rig = fixture();
    let mesh = LayeredMesh::build(&rig);
    let frame = evaluate(&rig, &mesh, &Params::neutral());
    for (layer, (_, positions)) in mesh.layers.iter().zip(frame.layers.iter()) {
        assert_eq!(&layer.vertices, positions);
    }
    // Determinism: twin run identical.
    assert_eq!(frame, evaluate(&rig, &mesh, &Params::neutral()));
}

fn single_vertex_mesh(name: &str, p: MeshPoint) -> LayeredMesh {
    LayeredMesh {
        layers: vec![Layer {
            name: name.into(),
            order: 0,
            rect: [p[0], p[1], p[0], p[1]],
            vertices: vec![p],
            uvs: vec![[0.0, 0.0]],
            indices: Vec::new(),
            cols: 1,
            rows: 1,
        }],
    }
}

fn eval_one(rig: &Rig, name: &str, p: MeshPoint, prm: &Params) -> MeshPoint {
    let mesh = single_vertex_mesh(name, p);
    evaluate(rig, &mesh, prm).layers[0].1[0]
}

#[test]
fn head_turn_matches_hand_computed() {
    let rig = fixture();
    // Vertex at the head centre: turn weight 1; parallax adds the
    // feature Gaussians at that point.
    let p = eval_one(
        &rig,
        "base",
        [200.0, 150.0],
        &Params {
            angle_x: 30.0,
            ..Params::neutral()
        },
    );
    let g_nose = (-(40.0f64 / 16.0).powi(2)).exp();
    let g_mouth = (-(80.0f64 / 14.0).powi(2)).exp();
    let g_eye = (-(50.0f64 / 34.0).powi(2)).exp();
    let g_ear = (-(105.0f64 / 14.0).powi(2)).exp();
    let sum = g_nose + g_mouth + 2.0 * g_eye + 2.0 * g_ear;
    let expected_dx = 40.0 * (1.0 + 0.30 * sum);
    assert!(approx(p[0], 200.0 + expected_dx, 1e-9), "got {p:?}");
    assert!(approx(p[1], 150.0, 1e-9));
}

#[test]
fn head_roll_matches_hand_computed() {
    let rig = fixture();
    // Vertex at pivot + (100, 0); only head roll acts.
    let p = eval_one(
        &rig,
        "base",
        [300.0, 290.0],
        &Params {
            angle_z: 30.0,
            ..Params::neutral()
        },
    );
    let g = (-((100.0f64 / 110.0).powi(2) + (140.0f64 / 130.0).powi(2))).exp();
    let hw = g * (50.0 / 80.0); // weightBand fade at y=290
    let th = 0.15 * hw;
    let expected = [200.0 + 100.0 * th.cos(), 290.0 + 100.0 * th.sin()];
    assert!(
        approx(p[0], expected[0], 1e-9) && approx(p[1], expected[1], 1e-9),
        "got {p:?}"
    );
}

#[test]
fn jaw_drop_matches_hand_computed() {
    let rig = fixture();
    let p = eval_one(
        &rig,
        "base",
        [200.0, 252.0],
        &Params {
            mouth_open_y: 1.0,
            ..Params::neutral()
        },
    );
    let jaw = 10.0 * (14.0 / 24.0); // band fade at y=252, Gaussian 1 at centre
    let lip = 6.0 * (-(22.0f64 / 14.0).powi(2)).exp();
    assert!(approx(p[1], 252.0 + jaw + lip, 1e-9), "got {p:?}");
    assert!(approx(p[0], 200.0, 1e-9));
}

#[test]
fn blink_and_gaze_match_hand_computed() {
    let rig = fixture();
    // Lid vertex on the top curve at the eye centre column
    // (x=150: top~138, mid=150) closes fully onto the mid-line.
    let p = eval_one(
        &rig,
        "eyeLidL",
        [150.0, 138.0],
        &Params {
            eye_open_l: 0.0,
            ..Params::neutral()
        },
    );
    assert!(approx(p[1], 150.0, 1e-6), "got {p:?}");
    // The bottom edge (s=1) does not move.
    let p = eval_one(
        &rig,
        "eyeLidL",
        [150.0, 162.0],
        &Params {
            eye_open_l: 0.0,
            ..Params::neutral()
        },
    );
    assert!(approx(p[1], 162.0, 1e-6));
    // Gaze: the eyeball translates by irisTravel at full gaze.
    let p = eval_one(
        &rig,
        "eyeBallL",
        [150.0, 150.0],
        &Params {
            eye_ball_x: 1.0,
            ..Params::neutral()
        },
    );
    assert!(approx(p[0], 158.0, 1e-9) && approx(p[1], 150.0, 1e-9));
    // Base-layer blink draws a vertex toward the mid-line by the
    // eye Gaussian.
    let p = eval_one(
        &rig,
        "base",
        [150.0, 144.0],
        &Params {
            eye_open_l: 0.0,
            ..Params::neutral()
        },
    );
    let g = (-(6.0f64 / 20.0).powi(2)).exp();
    assert!(approx(p[1], 144.0 + 6.0 * g, 1e-9), "got {p:?}");
}

#[test]
fn mouth_line_matches_hand_computed() {
    let rig = fixture();
    let line = mouth_line(&rig, &Params::neutral());
    assert_eq!(line, [[170.0, 230.0], [200.0, 234.0], [230.0, 230.0]]);
    let line = mouth_line(
        &rig,
        &Params {
            mouth_form: 1.0,
            mouth_open_y: 1.0,
            ..Params::neutral()
        },
    );
    assert!(approx(line[0][1], 222.5, 1e-12));
    assert!(approx(line[2][1], 222.5, 1e-12));
    assert!(approx(line[1][1], 252.0, 1e-12));
}

#[test]
fn accessory_skeleton_matches_hand_computed() {
    let rig = fixture();
    let acc = &rig.accessories[0];
    let (mid, tip) = accessory_skeleton(acc, 0.5);
    let rot = |p: [f64; 2], a: f64| {
        let (s, c) = a.sin_cos();
        let d = [p[0] - 330.0, p[1] - 180.0];
        [330.0 + d[0] * c - d[1] * s, 180.0 + d[0] * s + d[1] * c]
    };
    let exp_mid = rot([330.0 + 8.0 * 0.4, 180.0 + 80.0 * 0.4], 0.5 * 0.55);
    let exp_tip = rot([338.0, 260.0], 0.5);
    assert!(approx(mid[0], exp_mid[0], 1e-9) && approx(mid[1], exp_mid[1], 1e-9));
    assert!(approx(tip[0], exp_tip[0], 1e-9) && approx(tip[1], exp_tip[1], 1e-9));
}

#[test]
fn lid_sampling_matches_hand_computed() {
    // Diamond opening: vertical-line intersections are exact.
    let opening = vec![[0.0, 10.0], [10.0, 0.0], [20.0, 10.0], [10.0, 20.0]];
    let curves = sample_lid_curves(&opening).unwrap();
    assert_eq!(curves.x0, 0.0);
    assert_eq!(curves.x1, 20.0);
    assert!(approx(curves.top[0], 10.0, 1e-12) && approx(curves.bot[0], 10.0, 1e-12));
    let x12 = 240.0 / 23.0;
    assert!(approx(curves.top[12], x12 - 10.0, 1e-9));
    assert!(approx(curves.bot[12], 30.0 - x12, 1e-9));
}

#[test]
fn strand_first_step_matches_hand_computed() {
    let rig = fixture();
    let mut strand = rig.strands[0].clone();
    strand.nodes = vec![[100.0, 40.0], [100.0, 70.0], [100.0, 100.0], [100.0, 130.0]];
    // Nodes at arc fractions 0, 1/3, 2/3, 1 resample to the
    // quarter points of the 90px polyline.
    let rest = resample4(&strand.nodes);
    assert_eq!(
        rest,
        [[100.0, 40.0], [100.0, 62.5], [100.0, 85.0], [100.0, 107.5]]
    );
    let mut sim = StrandSim::new(&strand);
    sim.step([30.0, 0.0]);
    let n = sim.nodes();
    // accel_i = 90 * (30 * i/3) in x, 300 * i/3 in y; step = a/3600.
    assert!(
        approx(n[1][0], 100.25, 1e-9) && approx(n[1][1], 62.5 + 100.0 / 3600.0, 1e-9),
        "{n:?}"
    );
    assert!(approx(n[2][0], 100.5, 1e-9) && approx(n[2][1], 85.0 + 200.0 / 3600.0, 1e-9));
    assert!(approx(n[3][0], 100.75, 1e-9) && approx(n[3][1], 107.5 + 300.0 / 3600.0, 1e-9));
    assert_eq!(n[0], [100.0, 40.0]); // root pinned
    // Determinism + the max clamp holds under violent input.
    let mut sim2 = StrandSim::new(&strand);
    for _ in 0..30 {
        sim2.step([10_000.0, 0.0]);
    }
    for (i, node) in sim2.nodes().iter().enumerate().skip(1) {
        let rest = rest[i];
        let d = ((node[0] - rest[0]).powi(2) + (node[1] - rest[1]).powi(2)).sqrt();
        let cap = 8.0 * (i as f64 / 3.0).max(0.34);
        assert!(d <= cap + 1e-9, "node {i} displaced {d} beyond cap {cap}");
    }
}

#[test]
fn estimate_matches_hand_computed() {
    use lumen_meshrig::estimate::EyeLandmarks;
    let lm = Landmarks {
        eye_l: EyeLandmarks {
            outer: [270.0, 400.0],
            inner: [370.0, 400.0],
            top: [320.0, 385.0],
            bottom: [320.0, 415.0],
        },
        eye_r: EyeLandmarks {
            outer: [530.0, 400.0],
            inner: [430.0, 400.0],
            top: [480.0, 385.0],
            bottom: [480.0, 415.0],
        },
        nose_tip: [400.0, 470.0],
        mouth_l: [350.0, 540.0],
        mouth_r: [450.0, 540.0],
        mouth_bottom: [400.0, 556.0],
        chin: [400.0, 640.0],
        forehead: [400.0, 180.0],
        face_l: [200.0, 400.0],
        face_r: [600.0, 400.0],
        ear_l: None,
        ear_r: None,
        brow_l: [320.0, 360.0],
        brow_r: [480.0, 360.0],
        shoulder_l: [240.0, 820.0],
        shoulder_r: [560.0, 820.0],
    };
    let mut rig = estimate(800, 1000, &lm);
    assert!(approx(rig.head.cx, 400.0, 1e-12));
    assert!(approx(rig.head.rx, 224.0, 1e-12));
    assert!(approx(rig.head.shift_x, 28.0, 1e-12));
    assert!(approx(rig.head.shift_y, 25.0, 1e-12));
    assert!(approx(rig.face.eye_a.rx, 72.5, 1e-12));
    assert!(approx(rig.face.eye_a.ry, 33.0, 1e-12));
    assert!(approx(rig.mouth.half_len, 50.0, 1e-12));
    assert!(approx(rig.mouth.bow, 9.6, 1e-12));
    assert!(approx(rig.view.iris_travel.unwrap(), 15.0, 1e-12));
    assert_eq!(rig.view.gaze_center, Some([400.0, 400.0]));
    assert_eq!(rig.mesh.base_cell, 14);
    // Draft validates as a draft; completing the lids makes it
    // a complete, evaluable rig.
    rig.validate(Completeness::Draft).unwrap();
    complete_lids(&mut rig).unwrap();
    rig.validate(Completeness::Complete).unwrap();
    let mesh = LayeredMesh::build(&rig);
    let frame = evaluate(&rig, &mesh, &Params::neutral());
    for (layer, (_, positions)) in mesh.layers.iter().zip(frame.layers.iter()) {
        assert_eq!(&layer.vertices, positions);
    }
}

#[test]
fn iki_interop_is_lossless_both_directions() {
    // Declarations -> defaults -> Params == neutral.
    let decls = estate_parameter_decls();
    assert_eq!(decls.len(), Params::IDS.len());
    let defaults: Vec<(String, f64)> = decls.iter().map(|d| (d.id.clone(), d.default)).collect();
    assert_eq!(params_from_estate(&defaults).unwrap(), Params::neutral());
    // A planted pose round-trips exactly.
    let mut prm = Params::neutral();
    prm.angle_x = -12.5;
    prm.mouth_open_y = 0.75;
    prm.eye_ball_x = -0.5;
    prm.breath = 0.25;
    let values = estate_values_from_params(&prm);
    assert_eq!(params_from_estate(&values).unwrap(), prm);
    // Declarations survive a document round-trip.
    let doc = json!({"format": "estate-rig/1", "version": 1, "parameters": decls});
    assert_eq!(
        decls_from_estate_doc(&doc).unwrap(),
        estate_parameter_decls()
    );
    // An .iki-side expression value set drives the mesh rig.
    let pose = params_from_estate(&[
        ("ParamAngleX".into(), 20.0),
        ("ParamMouthOpenY".into(), 1.0),
    ])
    .unwrap();
    assert_eq!(pose.angle_x, 20.0);
    assert_eq!(pose.mouth_open_y, 1.0);
}

#[test]
fn mesh_param_mapping_round_trips() {
    let prm = mesh_to_estate(&[
        ("eyeOpen".into(), 0.5),
        ("yaw".into(), 15.0),
        ("blush".into(), 0.25),
        ("mouthForm".into(), -0.5),
    ])
    .unwrap();
    assert_eq!(prm.eye_open_l, 0.5);
    assert_eq!(prm.eye_open_r, 0.5);
    assert_eq!(prm.angle_x, 15.0);
    assert_eq!(prm.cheek, 0.25);
    let back = estate_to_mesh(&prm).unwrap();
    assert!(back.contains(&("eyeOpen".into(), 0.5)));
    assert!(back.contains(&("yaw".into(), 15.0)));
    assert_eq!(mesh_to_estate(&back).unwrap(), prm);
}

#[test]
fn adversarial_inputs_are_refused_by_name() {
    // Not JSON at all / wrong JSON shape.
    assert!(matches!(Rig::from_json("not json"), Err(RigError::Json(_))));
    assert!(matches!(Rig::from_json("[1,2]"), Err(RigError::Json(_))));
    assert!(matches!(Rig::from_json(""), Err(RigError::Json(_))));

    let mut doc: Value = serde_json::from_str(&fixture_json()).unwrap();
    let load = |doc: &Value| Rig::load(&doc.to_string(), Completeness::Complete);

    doc["version"] = json!(2);
    assert!(matches!(load(&doc), Err(RigError::UnsupportedVersion(2))));
    doc["version"] = json!(1);

    doc["head"]["weightBand"] = json!([340, 260]);
    assert!(matches!(load(&doc), Err(RigError::BadBand { .. })));
    doc["head"]["weightBand"] = json!([260, 340]);

    doc["head"]["rx"] = json!(-5);
    assert!(matches!(load(&doc), Err(RigError::NonPositive { .. })));
    doc["head"]["rx"] = json!(110);

    let eye0 = doc["eyes"][0].clone();
    doc["eyes"] = json!([eye0]);
    assert!(matches!(load(&doc), Err(RigError::EyeCount { .. })));

    let mut doc2: Value = serde_json::from_str(&fixture_json()).unwrap();
    doc2["eyes"][0].as_object_mut().unwrap().remove("top");
    assert!(matches!(
        Rig::load(&doc2.to_string(), Completeness::Draft),
        Err(RigError::PartialLidSamples { .. })
    ));
    let mut doc3: Value = serde_json::from_str(&fixture_json()).unwrap();
    doc3["eyes"][0]["top"] = json!(vec![0.0; 23]);
    assert!(matches!(
        Rig::load(&doc3.to_string(), Completeness::Complete),
        Err(RigError::LidSampleLen { .. })
    ));
    let mut doc4: Value = serde_json::from_str(&fixture_json()).unwrap();
    doc4["eyes"][0]["opening"] = json!([[0, 0], [1, 1]]);
    assert!(matches!(
        Rig::load(&doc4.to_string(), Completeness::Draft),
        Err(RigError::DegeneratePolygon { .. })
    ));
    let mut doc5: Value = serde_json::from_str(&fixture_json()).unwrap();
    doc5["accessories"][0]["split"] = json!(1.5);
    assert!(matches!(
        Rig::load(&doc5.to_string(), Completeness::Complete),
        Err(RigError::SplitOutOfRange { .. })
    ));
    let mut doc6: Value = serde_json::from_str(&fixture_json()).unwrap();
    doc6["accessories"][0]["box"] = json!([0, 0, 9999, 10]);
    assert!(matches!(
        Rig::load(&doc6.to_string(), Completeness::Complete),
        Err(RigError::BadBox { .. })
    ));
    let mut doc7: Value = serde_json::from_str(&fixture_json()).unwrap();
    doc7["strands"][0]["name"] = json!("bad name!");
    assert!(matches!(
        Rig::load(&doc7.to_string(), Completeness::Complete),
        Err(RigError::BadName { .. })
    ));

    // Non-finite geometry is refused, constructed in code.
    let mut rig = fixture();
    rig.head.rx = f64::INFINITY;
    assert!(matches!(
        rig.validate(Completeness::Complete),
        Err(RigError::NonFinite { .. })
    ));

    // Converters refuse unknown ids and out-of-range values.
    assert!(matches!(
        mesh_to_estate(&[("nope".into(), 1.0)]),
        Err(RigError::UnknownParameter(_))
    ));
    assert!(matches!(
        mesh_to_estate(&[("yaw".into(), 45.0)]),
        Err(RigError::ParamOutOfRange { .. })
    ));
    assert!(matches!(
        params_from_estate(&[("ParamNope".into(), 0.0)]),
        Err(RigError::UnknownParameter(_))
    ));
    assert!(matches!(
        params_from_estate(&[("ParamAngleX".into(), 31.0)]),
        Err(RigError::ParamOutOfRange { .. })
    ));
    // A narrowed estate-rig/1 declaration is refused (it would
    // lose values).
    let narrowed = json!({"parameters": [
        {"id": "ParamAngleX", "min": -10, "max": 10, "default": 0}
    ]});
    assert!(matches!(
        decls_from_estate_doc(&narrowed),
        Err(RigError::ParamOutOfRange { .. })
    ));
}
