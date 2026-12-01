//! Contract tests for the deterministic sprite renderer.
//! Every expectation is hand-computed from the rasterization
//! contract in the crate docs.

use lumen_engine::eval::{Evaluator, Pose, PoseNode, PoseSprite};
use lumen_engine::rig::Rig;
use lumen_render::{AtlasImage, Scene, Stage};

const RED: [u8; 4] = [255, 0, 0, 255];
const GREEN: [u8; 4] = [0, 255, 0, 255];
const BLUE: [u8; 4] = [0, 0, 255, 255];
const WHITE: [u8; 4] = [255, 255, 255, 255];
const BLACK: [u8; 4] = [0, 0, 0, 255];

/// One-node rig with one sprite binding over `cells` cells.
fn rig(cells: u32) -> Rig {
    let doc = format!(
        r#"{{
          "format": "lumen-rig/1",
          "name": "tiny-stage",
          "nodes": [{{"id": "n", "parent": null}}],
          "parameters": [{{"id": "cell", "default": [0.0, 0.0]}}],
          "morphs": [],
          "sprites": [{{"node": "n", "atlas": "atlas.png", "cell_parameter": "cell", "cells": {cells}}}]
        }}"#
    );
    Rig::parse(doc.as_bytes()).expect("rig parses")
}

/// Two-node rig with two sprite bindings (painter-order tests).
fn rig_two_sprites() -> Rig {
    let doc = r#"{
      "format": "lumen-rig/1",
      "name": "tiny-stage-2",
      "nodes": [{"id": "a", "parent": null}, {"id": "b", "parent": null}],
      "parameters": [{"id": "cell", "default": [0.0, 0.0]}],
      "morphs": [],
      "sprites": [
        {"node": "a", "atlas": "atlas.png", "cell_parameter": "cell", "cells": 4},
        {"node": "b", "atlas": "atlas.png", "cell_parameter": "cell", "cells": 4}
      ]
    }"#;
    Rig::parse(doc.as_bytes()).expect("rig parses")
}

/// Atlas of four solid 4x2 cells in a 2-column grid:
/// cell 0 red, cell 1 green, cell 2 blue, cell 3 white.
fn atlas() -> AtlasImage {
    let mut rgba = Vec::new();
    for y in 0..4 {
        for x in 0..8 {
            let colour = match (x / 4, y / 2) {
                (0, 0) => RED,
                (1, 0) => GREEN,
                (0, 1) => BLUE,
                _ => WHITE,
            };
            rgba.extend_from_slice(&colour);
        }
    }
    AtlasImage::from_rgba(8, 4, rgba).expect("atlas builds")
}

fn identity() -> [f32; 16] {
    [
        1.0, 0.0, 0.0, 0.0, //
        0.0, 1.0, 0.0, 0.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ]
}

fn pose_node(id: &str, matrix: [f32; 16]) -> PoseNode {
    PoseNode {
        id: id.to_string(),
        translation: [matrix[3], matrix[7], matrix[11]],
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0, 1.0, 1.0],
        matrix,
    }
}

fn pose(rig: &Rig, matrices: &[[f32; 16]], cells: &[u32]) -> Pose {
    Pose {
        frame: 0,
        nodes: rig
            .nodes
            .iter()
            .zip(matrices)
            .map(|(node, matrix)| pose_node(&node.id, *matrix))
            .collect(),
        parameters: Vec::new(),
        morphs: Vec::new(),
        sprites: rig
            .sprites
            .iter()
            .zip(cells)
            .map(|(binding, cell)| PoseSprite {
                node: rig.nodes[binding.node].id.clone(),
                atlas: binding.atlas.clone(),
                cell: *cell,
            })
            .collect(),
        exposure: Vec::new(),
        face: Vec::new(),
        applied_parameters: Vec::new(),
    }
}

fn scene(width: u32, height: u32, ppu: f32, origin: [f32; 2]) -> Scene {
    let stage = Stage::new(width, height, BLACK, ppu, origin).expect("stage builds");
    let mut scene = Scene::new(stage);
    scene
        .add_atlas("atlas.png", atlas(), 2)
        .expect("atlas adds");
    scene
}

#[test]
fn identity_places_cell_at_origin() {
    let rig = rig(4);
    let scene = scene(8, 4, 1.0, [0.0, 0.0]);
    let frame = scene
        .render(&rig, &pose(&rig, &[identity()], &[0]))
        .unwrap();
    assert_eq!(frame.pixel(0, 0), RED);
    assert_eq!(frame.pixel(3, 1), RED);
    assert_eq!(frame.pixel(4, 0), BLACK);
    assert_eq!(frame.pixel(0, 2), BLACK);
}

#[test]
fn cell_selection_draws_the_selected_cell() {
    let rig = rig(4);
    let scene = scene(8, 4, 1.0, [0.0, 0.0]);
    let frame = scene
        .render(&rig, &pose(&rig, &[identity()], &[3]))
        .unwrap();
    assert_eq!(frame.pixel(0, 0), WHITE);
    assert_eq!(frame.pixel(3, 1), WHITE);
}

#[test]
fn translation_offsets_by_stage_units() {
    let rig = rig(4);
    // ppu 8: model translation (0.5, 0.25) -> canvas (4, 2).
    let mut matrix = identity();
    matrix[3] = 0.5;
    matrix[7] = 0.25;
    let scene = scene(16, 8, 8.0, [0.0, 0.0]);
    let frame = scene.render(&rig, &pose(&rig, &[matrix], &[0])).unwrap();
    assert_eq!(frame.pixel(3, 2), BLACK);
    assert_eq!(frame.pixel(4, 2), RED);
    assert_eq!(frame.pixel(7, 3), RED);
    assert_eq!(frame.pixel(8, 2), BLACK);
    assert_eq!(frame.pixel(4, 4), BLACK);
}

#[test]
fn scale_magnifies_nearest_neighbour() {
    let rig = rig(4);
    let mut matrix = identity();
    matrix[0] = 2.0;
    matrix[5] = 2.0;
    let scene = scene(16, 8, 1.0, [0.0, 0.0]);
    let frame = scene.render(&rig, &pose(&rig, &[matrix], &[0])).unwrap();
    // The 4x2 red cell becomes an 8x4 red block.
    assert_eq!(frame.pixel(0, 0), RED);
    assert_eq!(frame.pixel(7, 3), RED);
    assert_eq!(frame.pixel(8, 0), BLACK);
    assert_eq!(frame.pixel(0, 4), BLACK);
}

#[test]
fn half_turn_flips_the_cell() {
    // Cell 0 with four distinct corner texels.
    let mut rgba = Vec::new();
    for y in 0..4 {
        for x in 0..8 {
            let colour = if (0..4).contains(&x) && (0..2).contains(&y) {
                match (x, y) {
                    (0, 0) => RED,
                    (3, 0) => GREEN,
                    (0, 1) => BLUE,
                    (3, 1) => WHITE,
                    _ => BLACK,
                }
            } else {
                BLACK
            };
            rgba.extend_from_slice(&colour);
        }
    }
    let stage = Stage::new(8, 4, BLACK, 1.0, [0.0, 0.0]).unwrap();
    let mut scene = Scene::new(stage);
    scene
        .add_atlas("atlas.png", AtlasImage::from_rgba(8, 4, rgba).unwrap(), 2)
        .unwrap();
    let rig = rig(4);
    // 180 degrees about z, re-anchored so the flipped cell
    // lands on the same 4x2 canvas rect.
    let matrix = [
        -1.0, 0.0, 0.0, 4.0, //
        0.0, -1.0, 0.0, 2.0, //
        0.0, 0.0, 1.0, 0.0, //
        0.0, 0.0, 0.0, 1.0,
    ];
    let frame = scene.render(&rig, &pose(&rig, &[matrix], &[0])).unwrap();
    assert_eq!(frame.pixel(0, 0), WHITE);
    assert_eq!(frame.pixel(3, 0), BLUE);
    assert_eq!(frame.pixel(0, 1), GREEN);
    assert_eq!(frame.pixel(3, 1), RED);
}

#[test]
fn painter_order_and_alpha_blend() {
    let rig = rig_two_sprites();
    let stage = Stage::new(8, 4, BLACK, 1.0, [0.0, 0.0]).unwrap();
    // Atlas whose cell 1 is half-alpha blue.
    let mut rgba = Vec::new();
    for y in 0..4 {
        for x in 0..8 {
            let colour = match (x / 4, y / 2) {
                (0, 0) => RED,
                (1, 0) => [0, 0, 255, 128],
                _ => BLACK,
            };
            rgba.extend_from_slice(&colour);
        }
    }
    let mut scene = Scene::new(stage);
    scene
        .add_atlas("atlas.png", AtlasImage::from_rgba(8, 4, rgba).unwrap(), 2)
        .unwrap();
    // a draws opaque red (cell 0); b draws half-alpha blue
    // (cell 1) over it: premultiplied source-over by hand —
    // r = 1 * (1 - 128/255) = 127/255, b = 128/255, a = 1.
    let frame = scene
        .render(&rig, &pose(&rig, &[identity(), identity()], &[0, 1]))
        .unwrap();
    assert_eq!(frame.pixel(0, 0), [127, 0, 128, 255]);
    // Reversed: opaque red over the blend wins outright.
    let frame = scene
        .render(&rig, &pose(&rig, &[identity(), identity()], &[1, 0]))
        .unwrap();
    assert_eq!(frame.pixel(0, 0), RED);
}

#[test]
fn transparent_texel_leaves_background_exact() {
    let rig = rig(4);
    let stage = Stage::new(8, 4, [10, 20, 30, 255], 1.0, [0.0, 0.0]).unwrap();
    let mut rgba = Vec::new();
    for _ in 0..32 {
        rgba.extend_from_slice(&[200, 100, 50, 0]);
    }
    let mut scene = Scene::new(stage);
    scene
        .add_atlas("atlas.png", AtlasImage::from_rgba(8, 4, rgba).unwrap(), 2)
        .unwrap();
    let frame = scene
        .render(&rig, &pose(&rig, &[identity()], &[0]))
        .unwrap();
    assert_eq!(frame.pixel(0, 0), [10, 20, 30, 255]);
    assert_eq!(frame.pixel(7, 3), [10, 20, 30, 255]);
}

#[test]
fn degenerate_transform_draws_nothing() {
    let rig = rig(4);
    let mut matrix = identity();
    matrix[0] = 0.0;
    matrix[5] = 0.0;
    let scene = scene(8, 4, 1.0, [0.0, 0.0]);
    let frame = scene.render(&rig, &pose(&rig, &[matrix], &[0])).unwrap();
    assert_eq!(frame.pixel(0, 0), BLACK);
    assert_eq!(frame.pixel(7, 3), BLACK);
}

#[test]
fn twin_scenes_render_byte_identical_and_cell_change_differs() {
    let rig = rig(4);
    let first = scene(8, 4, 1.0, [0.0, 0.0]);
    let second = scene(8, 4, 1.0, [0.0, 0.0]);
    let a = first
        .render(&rig, &pose(&rig, &[identity()], &[2]))
        .unwrap();
    let b = second
        .render(&rig, &pose(&rig, &[identity()], &[2]))
        .unwrap();
    assert_eq!(a.pixels(), b.pixels());
    assert_eq!(a.hash(), b.hash());
    let c = first
        .render(&rig, &pose(&rig, &[identity()], &[1]))
        .unwrap();
    assert_ne!(a.hash(), c.hash());
}

#[test]
fn png_roundtrip_preserves_pixels() {
    let rig = rig(4);
    let scene = scene(8, 4, 1.0, [0.0, 0.0]);
    let frame = scene
        .render(&rig, &pose(&rig, &[identity()], &[1]))
        .unwrap();
    let decoded = AtlasImage::decode_png(&frame.to_png().unwrap()).unwrap();
    assert_eq!(decoded.width(), frame.width());
    assert_eq!(decoded.height(), frame.height());
    let stage = Stage::new(8, 4, BLACK, 1.0, [0.0, 0.0]).unwrap();
    let mut check = Scene::new(stage);
    check.add_atlas("atlas.png", decoded, 2).unwrap();
    let again = check
        .render(&rig, &pose(&rig, &[identity()], &[0]))
        .unwrap();
    assert_eq!(again.pixel(0, 0), GREEN);
}

#[test]
fn evaluator_pose_drives_cell_selection() {
    let rig = rig(4);
    let clip = r#"{
      "format": "torogao-motion-clip/2",
      "name": "tiny-cell-step",
      "rig": "0000000000000000000000000000000000000000000000000000000000000000",
      "rate": {"num": 30, "den": 1},
      "range": {"start": 0, "end": 10},
      "loop": null,
      "channels": [
        {"target": {"kind": "parameter", "name": "cell", "property": "value"},
         "keys": [
           {"frame": 0, "value": 0.0, "interp": "step"},
           {"frame": 5, "value": 2.0, "interp": "step"}
         ]}
      ],
      "op_log": [{"seq": 0, "actor": "agent", "session": "lumen-u4-render-test", "op": "author"}]
    }"#;
    let mut evaluator = Evaluator::new(rig.clone());
    evaluator.load_clip(clip.as_bytes()).unwrap();
    let scene = scene(8, 4, 1.0, [0.0, 0.0]);
    let at0 = evaluator.evaluate(0);
    assert_eq!(at0.sprites[0].cell, 0);
    let frame0 = scene.render(&rig, &at0).unwrap();
    assert_eq!(frame0.pixel(0, 0), RED);
    let at5 = evaluator.evaluate(5);
    assert_eq!(at5.sprites[0].cell, 2);
    let frame5 = scene.render(&rig, &at5).unwrap();
    assert_eq!(frame5.pixel(0, 0), BLUE);
}

#[test]
fn refusals_are_typed() {
    let rig = rig(4);
    let stage = Stage::new(8, 4, BLACK, 1.0, [0.0, 0.0]).unwrap();
    // No atlas registered.
    let empty = Scene::new(stage.clone());
    let error = empty
        .render(&rig, &pose(&rig, &[identity()], &[0]))
        .unwrap_err();
    assert_eq!(error.code(), "LMN-RND-002");
    // Grid that does not divide the binding's cells.
    let mut bad_grid = Scene::new(stage.clone());
    bad_grid.add_atlas("atlas.png", atlas(), 3).unwrap();
    let error = bad_grid
        .render(&rig, &pose(&rig, &[identity()], &[0]))
        .unwrap_err();
    assert_eq!(error.code(), "LMN-RND-003");
    // Pose from a different shape of rig.
    let other = rig_two_sprites();
    let mut scene = Scene::new(stage);
    scene.add_atlas("atlas.png", atlas(), 2).unwrap();
    let error = scene
        .render(&rig, &pose(&other, &[identity(), identity()], &[0, 0]))
        .unwrap_err();
    assert_eq!(error.code(), "LMN-RND-004");
    // Stage validation.
    assert_eq!(
        Stage::new(0, 4, BLACK, 1.0, [0.0, 0.0]).unwrap_err().code(),
        "LMN-RND-001"
    );
    assert_eq!(
        Stage::new(8, 4, BLACK, 0.0, [0.0, 0.0]).unwrap_err().code(),
        "LMN-RND-001"
    );
}
