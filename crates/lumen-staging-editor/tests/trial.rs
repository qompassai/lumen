//! Trial for the staging editor (OpenToonz adaptation
//! Item 6 gap-build): the Route E MoonDeep exemplar restage
//! — the same scene the `lumen-multiplane/1` trial stages
//! as data — staged a second time entirely through the
//! editor's commands, starting from a minimal seed scene.
//!
//! The two authoring routes must produce the same staging:
//! identical canonical bytes, identical frozen bytes,
//! identical resolved placements at every frame, and
//! identical composited pixels at the checked frames. The
//! compositor is test machinery: each plate is the
//! field-sized quad in plate-local millimetres, splatted
//! back-to-front through the resolved placement's inverse
//! affine, one byte per layer — the placements are the
//! pipeline's complete render input, so identical pixels
//! over them is the render equality the two routes owe.

use lumen_engine::multiplane::{
    CameraKey, LayerKey, Multiplane, canonical_bytes, freeze_scene, parse_scene, resolve,
};
use lumen_staging_editor::Editor;
use serde_json::{Value, json};

/// The exemplar restaged as data (the engine trial's
/// document): one pegbar, a 48 mm pan over 24 frames at
/// 12 fps, the four declared Route E bands as layers.
fn restaged_doc() -> Value {
    let layer = |name: &str, asset: &str, parallax: f64| {
        json!({
            "name": name,
            "asset": asset,
            "pegbar": "stage-main",
            "peg_offset": [0.0, 0.0],
            "parallax": parallax,
            "keys": [{
                "frame": 0, "position": [0.0, 0.0], "rotation_deg": 0.0,
                "scale": [1.0, 1.0], "shear": [0.0, 0.0], "interp": "step"
            }]
        })
    };
    json!({
        "format": "lumen-multiplane/1",
        "name": "moondeep-chamber-restage",
        "rate": {"num": 12, "den": 1},
        "range": {"start": 0, "end": 24},
        "pegbars": [{
            "name": "stage-main",
            "origin": [0.0, 0.0],
            "anchors": [
                {"name": "centre", "point": [0.0, 0.0]},
                {"name": "tl", "point": [-480.0, 270.0]},
                {"name": "tr", "point": [480.0, 270.0]},
                {"name": "bl", "point": [-480.0, -270.0]},
                {"name": "br", "point": [480.0, -270.0]}
            ]
        }],
        "camera": {
            "field_width_mm": 960.0,
            "field_height_mm": 540.0,
            "dpi": 25.4,
            "keys": [
                {"frame": 0, "centre": [0.0, 0.0], "zoom": 1.0,
                 "rotation_deg": 0.0, "interp": "linear"},
                {"frame": 24, "centre": [48.0, 0.0], "zoom": 1.0,
                 "rotation_deg": 0.0, "interp": "step"}
            ]
        },
        "layers": [
            layer("far", "layers/far.png", 0.25),
            layer("mid", "layers/mid.png", 0.50),
            layer("stage", "layers/floor.png", 1.00),
            layer("near", "layers/near.png", 1.50)
        ]
    })
}

/// The smallest scene the editor can open and grow: the
/// restage's first layer and first camera key, nothing
/// else. Every other element of the restage arrives
/// through a command.
fn seed_doc() -> Value {
    json!({
        "format": "lumen-multiplane/1",
        "name": "seed",
        "rate": {"num": 12, "den": 1},
        "range": {"start": 0, "end": 24},
        "pegbars": [{
            "name": "stage-main",
            "origin": [0.0, 0.0],
            "anchors": []
        }],
        "camera": {
            "field_width_mm": 960.0,
            "field_height_mm": 540.0,
            "dpi": 25.4,
            "keys": [
                {"frame": 0, "centre": [0.0, 0.0], "zoom": 1.0,
                 "rotation_deg": 0.0, "interp": "linear"}
            ]
        },
        "layers": [{
            "name": "far",
            "asset": "layers/far.png",
            "pegbar": "stage-main",
            "peg_offset": [0.0, 0.0],
            "parallax": 0.25,
            "keys": [{
                "frame": 0, "position": [0.0, 0.0], "rotation_deg": 0.0,
                "scale": [1.0, 1.0], "shear": [0.0, 0.0], "interp": "step"
            }]
        }]
    })
}

fn layer_key() -> LayerKey {
    LayerKey {
        frame: 0,
        position: [0.0, 0.0],
        rotation_deg: 0.0,
        scale: [1.0, 1.0],
        shear: [0.0, 0.0],
        interp: "step".to_string(),
    }
}

/// Stages the restage entirely through editor commands.
fn editor_staged() -> Editor {
    let seed = canonical_bytes(&seed_doc());
    let mut editor = Editor::open(seed.as_bytes()).expect("the seed opens");
    editor
        .set_name("moondeep-chamber-restage")
        .expect("names the scene");
    for (name, point) in [
        ("centre", [0.0, 0.0]),
        ("tl", [-480.0, 270.0]),
        ("tr", [480.0, 270.0]),
        ("bl", [-480.0, -270.0]),
        ("br", [480.0, -270.0]),
    ] {
        editor
            .add_anchor("stage-main", name, point)
            .expect("adds an anchor");
    }
    editor
        .add_camera_key(CameraKey {
            frame: 24,
            centre: [48.0, 0.0],
            zoom: 1.0,
            rotation_deg: 0.0,
            interp: "step".to_string(),
        })
        .expect("adds the pan key");
    for (name, asset, parallax) in [
        ("mid", "layers/mid.png", 0.50),
        ("stage", "layers/floor.png", 1.00),
        ("near", "layers/near.png", 1.50),
    ] {
        editor
            .add_layer(
                name,
                asset,
                "stage-main",
                [0.0, 0.0],
                parallax,
                &[layer_key()],
            )
            .expect("adds a layer");
    }
    editor
}

/// Composites a scene at one frame: every plate is the
/// field quad in plate-local millimetres, drawn back to
/// front through its resolved placement; a pixel carries
/// the front-most plate index that covers it (0 = empty).
fn composite(scene: &Multiplane, frame: i64) -> Vec<u8> {
    let resolved = resolve(scene, frame).expect("resolves");
    let width = resolved.width_px as usize;
    let height = resolved.height_px as usize;
    let half = [
        scene.camera.field_width_mm / 2.0,
        scene.camera.field_height_mm / 2.0,
    ];
    let mut raster = vec![0u8; width * height];
    for placement in &resolved.placements {
        let [a, b, c, d, e, f] = placement.affine;
        let determinant = a * d - b * c;
        assert!(determinant != 0.0, "a placement is invertible");
        for y in 0..height {
            for x in 0..width {
                let sx = x as f64 + 0.5;
                let sy = y as f64 + 0.5;
                let qx = (d * (sx - e) - b * (sy - f)) / determinant;
                let qy = (-c * (sx - e) + a * (sy - f)) / determinant;
                if qx.abs() <= half[0] && qy.abs() <= half[1] {
                    raster[y * width + x] = (placement.z + 1) as u8;
                }
            }
        }
    }
    raster
}

#[test]
fn editor_staged_scene_is_byte_identical_to_the_data_authored_scene() {
    let editor = editor_staged();
    assert_eq!(
        editor.stage().to_bytes(),
        canonical_bytes(&restaged_doc()),
        "the two authoring routes produce one document"
    );
    // The command history that produced it is inspectable:
    // 1 rename + 5 anchors + 1 camera key + 3 layers.
    let view = editor.stack_view();
    assert_eq!(view.len(), 10);
    assert!(view.iter().all(|entry| entry.applied));
    assert_eq!(view[0].name, "set-name");
    assert_eq!(view[9].name, "add-layer");
}

#[test]
fn editor_staged_scene_freezes_identically() {
    let editor = editor_staged();
    let frozen_from_editor = editor.stage().freeze_bytes().expect("freezes");
    let frozen_from_data = freeze_scene(&restaged_doc()).expect("freezes");
    assert_eq!(
        frozen_from_editor,
        lumen_engine::canonical::to_canonical_json(&frozen_from_data),
        "the frozen bytes agree across routes"
    );
}

#[test]
fn editor_staged_scene_resolves_and_renders_identically() {
    let editor = editor_staged();
    let from_editor = parse_scene(editor.stage().to_bytes().as_bytes()).expect("parses");
    let from_data = parse_scene(canonical_bytes(&restaged_doc()).as_bytes()).expect("parses");
    assert_eq!(from_editor, from_data, "the typed scenes are one scene");
    for frame in 0..=24 {
        assert_eq!(
            resolve(&from_editor, frame).expect("resolves"),
            resolve(&from_data, frame).expect("resolves"),
            "placements agree at frame {frame}"
        );
    }
    let mut hashes = Vec::new();
    for frame in [0, 12, 24] {
        let pixels_editor = composite(&from_editor, frame);
        let pixels_data = composite(&from_data, frame);
        assert_eq!(
            pixels_editor, pixels_data,
            "composited pixels agree at frame {frame}"
        );
        hashes.push(lumen_engine::canonical::sha256_hex(&pixels_editor));
    }
    // Control: the pan actually moves the plates — the
    // checked frames are not three copies of one raster.
    assert_ne!(hashes[0], hashes[2], "frame 0 and frame 24 differ");
    assert_ne!(hashes[0], hashes[1], "frame 0 and frame 12 differ");
}
