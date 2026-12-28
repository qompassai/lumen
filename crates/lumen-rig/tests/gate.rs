//! The item-7 gate set (spec §6) for `lumen-rig`:
//! planted synthetic layers with known geometry → exact
//! measurements; layers → rig → own-validator pass → driven
//! renders at rest + planted poses differing where they must;
//! double-run determinism; author → write → read → write
//! byte-identical; planted bad rigs and adversarial inputs refused
//! by name, never a panic.

use std::collections::BTreeMap;

use lumen_rig::measure::LayerImage;
use lumen_rig::model::{Model, param, parse_model, validate, write_model};
use lumen_rig::png::{RgbaImage, decode_png, encode_png};
use lumen_rig::{build_rig, measure_layers, probe, render_pose};

const W: u32 = 200;
const H: u32 = 240;

fn layer(role: &str, draw: impl Fn(&mut RgbaImage)) -> LayerImage {
    let mut img = RgbaImage::new(W, H);
    draw(&mut img);
    LayerImage {
        role: role.to_string(),
        image: img,
    }
}

fn fill(img: &mut RgbaImage, x0: u32, y0: u32, x1: u32, y1: u32, px: [u8; 4]) {
    for y in y0..y1 {
        for x in x0..x1 {
            img.set_pixel(x, y, px);
        }
    }
}

fn ellipse(img: &mut RgbaImage, cx: f64, cy: f64, rx: f64, ry: f64, px: [u8; 4]) {
    for y in 0..img.height {
        for x in 0..img.width {
            let dx = (f64::from(x) - cx) / rx;
            let dy = (f64::from(y) - cy) / ry;
            if dx * dx + dy * dy <= 1.0 {
                img.set_pixel(x, y, px);
            }
        }
    }
}

const SKIN: [u8; 4] = [240, 200, 170, 255];
const WHITE: [u8; 4] = [250, 250, 250, 255];
const DARK: [u8; 4] = [30, 20, 20, 255];
const HAIR: [u8; 4] = [90, 60, 140, 255];

/// The planted layer set. Known geometry:
/// - face: ellipse centre (100, 90), radii (60, 70) → bbox
///   x 40..=160, y 20..=160 (w 121, h 141).
/// - eye_L (character's left, +x side): rect x 115..135, y 78..90
///   (w 20, h 12, centre (125, 84)); eye_R mirrored: x 65..85.
/// - iris_L: rect x 120..130, y 79..89 (10x10, inside eye_L).
/// - mouth: rect x 85..115, y 125..137 skin-dark border with a dark
///   interior rect x 90..110, y 128..134 → dark runs rows 6, cols 20.
/// - hair_front: rect x 35..165, y 10..35. body: rect x 55..145,
///   y 165..235.
fn planted_layers() -> Vec<LayerImage> {
    vec![
        layer("face", |img| ellipse(img, 100.0, 90.0, 60.0, 70.0, SKIN)),
        layer("eye_L", |img| fill(img, 115, 78, 135, 90, WHITE)),
        layer("eye_R", |img| fill(img, 65, 78, 85, 90, WHITE)),
        layer("iris_L", |img| fill(img, 120, 79, 130, 89, DARK)),
        layer("iris_R", |img| fill(img, 70, 79, 80, 89, DARK)),
        layer("mouth", |img| {
            fill(img, 85, 125, 115, 137, [180, 90, 90, 255]);
            fill(img, 90, 128, 110, 134, DARK);
        }),
        layer("hair_front", |img| fill(img, 35, 10, 165, 35, HAIR)),
        layer("body", |img| {
            fill(img, 55, 165, 145, 235, [80, 120, 200, 255])
        }),
    ]
}

#[test]
fn planted_measurements_are_exact() {
    let report = measure_layers(&planted_layers()).expect("measure");
    assert_eq!(report.canvas, [W, H]);
    let face = report.layer("face").expect("face");
    assert_eq!(
        (face.bbox.x, face.bbox.y, face.bbox.w, face.bbox.h),
        (40, 20, 121, 141),
        "face ellipse bbox"
    );
    assert_eq!(face.coverage, {
        // Counted independently: pixels of the ellipse.
        let mut n = 0u64;
        for y in 0..H {
            for x in 0..W {
                let dx = (f64::from(x) - 100.0) / 60.0;
                let dy = (f64::from(y) - 90.0) / 70.0;
                if dx * dx + dy * dy <= 1.0 {
                    n += 1;
                }
            }
        }
        n
    });
    let eye_l = report.layer("eye_L").expect("eye_L");
    assert_eq!(
        (eye_l.bbox.x, eye_l.bbox.y, eye_l.bbox.w, eye_l.bbox.h),
        (115, 78, 20, 12)
    );
    assert_eq!(eye_l.centroid, [124.5, 83.5]);
    // Eye row = mean of the iris centres: iris box y 79, h 10 ->
    // centre 84. Head span across the ±10 band of the face ellipse
    // at those rows: rows 74..94, widest at y=90 -> x from 40 to 160.
    assert_eq!(report.eye_row, 84.0);
    assert_eq!(report.head_half_width, 60.5);
    // Mouth dark runs: interior rect 20 wide, 6 tall.
    assert_eq!(report.mouth_dark, Some([6, 20]));
    // Turn fit: raw 0.30 * 60.5 = 18.15; room to the plate edge
    // from the rightmost feature (eye_L right = 135 → plate right
    // 161 - 135 = 26) does not bind on x; on y the mouth bottom
    // (137) leaves 161 - 137 = 24 ≥ 0.18 * 60.5 = 10.89.
    assert!((report.turn_shift_x - 18.15).abs() < 1e-9);
    assert!((report.turn_shift_y - 10.89).abs() < 1e-9);
    assert!(!report.turn_clamped);
    assert!(report.flags.is_empty(), "flags: {:?}", report.flags);
}

#[test]
fn layers_to_rig_to_renders() {
    let layers = planted_layers();
    let model = build_rig(&layers, "planted").expect("rig");
    validate(&model).expect("own validator passes the built rig");
    assert_eq!(model.format, "estate-rig/1");
    assert!(model.generator.is_some());

    let rest = render_pose(&model, &BTreeMap::new()).expect("rest render");
    let rest2 = render_pose(&model, &BTreeMap::new()).expect("rest re-render");
    assert_eq!(rest.png, rest2.png, "re-render is byte-identical");

    let mut mouth_open = BTreeMap::new();
    mouth_open.insert(param::MOUTH_OPEN_Y.to_string(), 1.0);
    let open = render_pose(&model, &mouth_open).expect("mouth-open render");
    assert_ne!(rest.png, open.png, "mouth open must change the frame");

    let mut blink = BTreeMap::new();
    blink.insert(param::EYE_L_OPEN.to_string(), 0.0);
    blink.insert(param::EYE_R_OPEN.to_string(), 0.0);
    let shut = render_pose(&model, &blink).expect("blink render");
    assert_ne!(rest.png, shut.png, "blink must change the frame");

    let mut turn = BTreeMap::new();
    turn.insert(param::ANGLE_X.to_string(), 30.0);
    let turned = render_pose(&model, &turn).expect("turn render");
    assert_ne!(rest.png, turned.png, "head turn must change the frame");

    let report = probe(&model).expect("probe");
    assert!(
        report.ok,
        "probe degenerate parts: {:?}",
        report.degenerate_parts
    );
}

#[test]
fn double_run_is_byte_identical() {
    let a = build_rig(&planted_layers(), "planted").expect("rig a");
    let b = build_rig(&planted_layers(), "planted").expect("rig b");
    assert_eq!(write_model(&a).unwrap(), write_model(&b).unwrap());
}

#[test]
fn round_trip_is_byte_identical() {
    let model = build_rig(&planted_layers(), "planted").expect("rig");
    let first = write_model(&model).expect("write");
    let back = parse_model(&first).expect("read back");
    let second = write_model(&back).expect("write again");
    assert_eq!(first, second);
}

/// Take the built model as JSON, plant one defect, and return the
/// validator's refusal.
fn planted_refusal(mutate: impl Fn(&mut serde_json::Value)) -> String {
    let model = build_rig(&planted_layers(), "planted").expect("rig");
    let mut v: serde_json::Value = serde_json::from_str(&write_model(&model).unwrap()).unwrap();
    mutate(&mut v);
    let text = serde_json::to_string(&v).unwrap();
    match parse_model(&text) {
        Ok(_) => panic!("planted defect was accepted"),
        Err(e) => e,
    }
}

#[test]
fn planted_bad_rigs_are_refused_by_name() {
    // Binding naming an undeclared parameter.
    let e = planted_refusal(|v| {
        v["parts"][0]["bindings"] = serde_json::json!([
            { "parameter": "ParamNope", "channel": "translateX", "from": 0, "to": 1 }
        ]);
    });
    assert!(e.contains("undeclared parameter"), "{e}");

    // Keyform value out of the parameter's range.
    let e = planted_refusal(|v| {
        let parts = v["parts"].as_array_mut().unwrap();
        let mouth = parts.iter_mut().find(|p| p["id"] == "mouth").unwrap();
        mouth["warps"][0]["keyforms"][1]["value"] = serde_json::json!(2.0);
    });
    assert!(e.contains("out of range"), "{e}");

    // Warp grid written bottom-row-first.
    let e = planted_refusal(|v| {
        let defs = v["deformers"].as_array_mut().unwrap();
        let warp = defs.iter_mut().find(|d| d["id"] == "faceWarp").unwrap();
        let pts = warp["grid"]["points"].as_array().unwrap().clone();
        // Reverse the three rows (each row = 3 points = 6 numbers).
        let mut flipped = Vec::new();
        for r in (0..3).rev() {
            flipped.extend_from_slice(&pts[r * 6..r * 6 + 6]);
        }
        warp["grid"]["points"] = serde_json::Value::Array(flipped);
    });
    assert!(
        e.contains("bottom-row-first") || e.contains("strictly decrease"),
        "{e}"
    );

    // Warp-under-warp.
    let e = planted_refusal(|v| {
        let defs = v["deformers"].as_array_mut().unwrap();
        let grid = defs.iter().find(|d| d["id"] == "faceWarp").unwrap()["grid"].clone();
        defs.push(serde_json::json!({
            "kind": "warp", "id": "warp2", "parent": "faceWarp", "grid": grid
        }));
    });
    assert!(e.contains("warp-under-warp"), "{e}");

    // Clipless mask: iris clipped to a part with no mesh.
    let e = planted_refusal(|v| {
        let parts = v["parts"].as_array_mut().unwrap();
        let body = parts.iter_mut().find(|p| p["id"] == "body").unwrap();
        body.as_object_mut().unwrap().remove("mesh");
        let iris = parts.iter_mut().find(|p| p["id"] == "iris_L").unwrap();
        iris["clip"] = serde_json::json!({ "masks": ["body"] });
    });
    assert!(e.contains("carries no mesh"), "{e}");

    // Physics input == output.
    let e = planted_refusal(|v| {
        v["physics"][0]["input"]["parameter"] = serde_json::json!("ParamHairSwayX");
    });
    assert!(
        e.contains("input == output") || e.contains("equals the output"),
        "{e}"
    );

    // Wrong format marker.
    let e = planted_refusal(|v| {
        v["format"] = serde_json::json!("iki/1");
    });
    assert!(e.contains("wrong format marker"), "{e}");
}

#[test]
fn adversarial_inputs_are_refused_by_name() {
    // Corrupt PNG bytes.
    let e = decode_png(b"not a png at all", "layer face").unwrap_err();
    assert!(e.contains("corrupt PNG"), "{e}");

    // Empty layer set.
    let e = measure_layers(&[]).unwrap_err();
    assert!(e.contains("empty layer set"), "{e}");

    // Zero-alpha layer.
    let mut layers = planted_layers();
    layers.push(layer("nose", |_| {}));
    let e = measure_layers(&layers).unwrap_err();
    assert!(e.contains("zero-alpha"), "{e}");

    // Missing required role.
    let layers: Vec<LayerImage> = planted_layers()
        .into_iter()
        .filter(|l| l.role != "face")
        .collect();
    let e = measure_layers(&layers).unwrap_err();
    assert!(e.contains("missing required role face"), "{e}");

    // Partial lip set.
    let mut layers: Vec<LayerImage> = planted_layers()
        .into_iter()
        .filter(|l| l.role != "mouth")
        .collect();
    layers.push(layer("mouth_inner", |img| {
        fill(img, 90, 128, 110, 134, DARK)
    }));
    let e = measure_layers(&layers).unwrap_err();
    assert!(e.contains("lip set is partial"), "{e}");

    // Malformed JSON.
    let e = parse_model("{not json").unwrap_err();
    assert!(e.contains("malformed"), "{e}");

    // PNG round-trip sanity for the fixture path itself.
    let img = RgbaImage::new(4, 4);
    let bytes = encode_png(&img).expect("encode");
    let back = decode_png(&bytes, "fixture").expect("decode");
    assert_eq!(back, img);

    // A hand-authored minimal model validates and round-trips.
    let minimal = Model {
        format: "estate-rig/1".to_string(),
        version: 1,
        name: "minimal".to_string(),
        generator: None,
        canvas: lumen_rig::model::Canvas {
            width: 10.0,
            height: 10.0,
        },
        parameters: vec![],
        textures: vec![],
        parts: vec![],
        deformers: vec![],
        physics: vec![],
        physics_chains: vec![],
        expressions: vec![],
        motions: Default::default(),
        loops: Default::default(),
    };
    let text = write_model(&minimal).expect("write minimal");
    let back = parse_model(&text).expect("parse minimal");
    assert_eq!(write_model(&back).unwrap(), text);
}
