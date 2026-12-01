//! Trial for the float mastering output (OpenToonz walk
//! Item 14): one existing frozen scene — the tiny-stage rig
//! and atlas of the renderer's contract tests, a frozen
//! artefact identified by the SHA-256 of its rig document —
//! rendered to an EXR sequence through the new mastering
//! path and to the existing RGBA8 delivery path.
//!
//! Verifications, all mechanical:
//! - EXR values read back equal the scene's stated colours
//!   (the atlas cells are solid red / green / blue);
//! - the mastering path is twin-run byte-identical;
//! - the delivery path is unchanged: its frame hash is
//!   pinned below to the value the pre-mastering renderer
//!   produced for this scene.

use lumen_engine::eval::{Pose, PoseNode, PoseSprite};
use lumen_engine::rig::Rig;
use lumen_render::mastering::{
    FloatDepth, FrameMetadata, MasterCompression, MasteringSettings, read_frame, sha256_hex,
    write_sequence,
};
use lumen_render::{AtlasImage, Scene, Stage};

const RIG_DOC: &str = r#"{
  "format": "lumen-rig/1",
  "name": "tiny-stage",
  "nodes": [{"id": "n", "parent": null}],
  "parameters": [{"id": "cell", "default": [0.0, 0.0]}],
  "morphs": [],
  "sprites": [{"node": "n", "atlas": "atlas.png", "cell_parameter": "cell", "cells": 4}]
}"#;

/// The delivery frame hash for cell 0 of this scene, as the
/// renderer produced it before the mastering path existed
/// (the render() refactor must not move it).
const DELIVERY_HASH_CELL0: &str =
    "5ed2cb747cf2014feda8638a6894704f15eb46c867ce7bae38d0447556f80549";

fn atlas() -> AtlasImage {
    // Four solid 4x2 cells in a 2-column grid:
    // cell 0 red, cell 1 green, cell 2 blue, cell 3 white.
    let mut rgba = Vec::new();
    for y in 0..4 {
        for x in 0..8 {
            let colour = match (x / 4, y / 2) {
                (0, 0) => [255, 0, 0, 255],
                (1, 0) => [0, 255, 0, 255],
                (0, 1) => [0, 0, 255, 255],
                _ => [255, 255, 255, 255],
            };
            rgba.extend_from_slice(&colour);
        }
    }
    AtlasImage::from_rgba(8, 4, rgba).expect("atlas builds")
}

fn scene() -> Scene {
    let stage = Stage::new(4, 2, [0, 0, 0, 255], 1.0, [0.0, 0.0]).expect("stage builds");
    let mut scene = Scene::new(stage);
    scene
        .add_atlas("atlas.png", atlas(), 2)
        .expect("atlas adds");
    scene
}

fn pose(rig: &Rig, cell: u32) -> Pose {
    Pose {
        frame: 0,
        nodes: rig
            .nodes
            .iter()
            .map(|node| PoseNode {
                id: node.id.clone(),
                translation: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0, 1.0, 1.0],
                matrix: [
                    1.0, 0.0, 0.0, 0.0, //
                    0.0, 1.0, 0.0, 0.0, //
                    0.0, 0.0, 1.0, 0.0, //
                    0.0, 0.0, 0.0, 1.0,
                ],
            })
            .collect(),
        parameters: Vec::new(),
        morphs: Vec::new(),
        sprites: rig
            .sprites
            .iter()
            .map(|binding| PoseSprite {
                node: rig.nodes[binding.node].id.clone(),
                atlas: binding.atlas.clone(),
                cell,
            })
            .collect(),
        face: Vec::new(),
        applied_parameters: Vec::new(),
        exposure: Vec::new(),
    }
}

#[test]
fn mastering_trial_sequence_matches_stated_colours() {
    let rig = Rig::parse(RIG_DOC.as_bytes()).expect("rig parses");
    let freeze = sha256_hex(RIG_DOC.as_bytes());
    let scene = scene();
    let settings = MasteringSettings {
        depth: FloatDepth::Half,
        compression: MasterCompression::Zip,
    };
    let stated: [[f32; 4]; 3] = [
        [1.0, 0.0, 0.0, 1.0],
        [0.0, 1.0, 0.0, 1.0],
        [0.0, 0.0, 1.0, 1.0],
    ];
    let frames: Vec<_> = (0..3u32)
        .map(|cell| {
            let frame = scene
                .render_float(&rig, &pose(&rig, cell))
                .expect("float render");
            let metadata =
                FrameMetadata::new(cell, "tiny-stage", freeze.clone()).expect("metadata");
            (frame, metadata)
        })
        .collect();
    let dir = tempfile::tempdir().expect("tempdir");
    let entries = write_sequence(&frames, dir.path(), &settings).expect("sequence writes");
    assert_eq!(entries.len(), 3);
    for (cell, entry) in entries.iter().enumerate() {
        let bytes = std::fs::read(dir.path().join(&entry.file_name)).expect("frame file");
        assert_eq!(sha256_hex(&bytes), entry.sha256);
        let back = read_frame(&bytes).expect("read-back");
        assert_eq!(back.metadata.frame_number, cell as u32);
        assert_eq!(back.metadata.freeze_hash, freeze);
        // Every pixel of the frame is the cell's stated
        // colour, exactly (all values are half-representable).
        for pixel in back.frame.pixels() {
            assert_eq!(
                *pixel, stated[cell],
                "frame {cell} pixel drifted from its stated colour"
            );
        }
        // Twin-run: rendering + writing again is byte-identical.
        let again = scene
            .render_mastering_exr(&rig, &pose(&rig, cell as u32), &frames[cell].1, &settings)
            .expect("twin render");
        assert_eq!(again, bytes, "frame {cell} is not twin-run identical");
    }
}

#[test]
fn delivery_path_is_unchanged() {
    let rig = Rig::parse(RIG_DOC.as_bytes()).expect("rig parses");
    let scene = scene();
    let frame = scene.render(&rig, &pose(&rig, 0)).expect("delivery render");
    assert_eq!(frame.pixel(0, 0), [255, 0, 0, 255]);
    assert_eq!(
        frame.hash(),
        DELIVERY_HASH_CELL0,
        "the delivery path's frame hash moved; the mastering refactor changed delivery output"
    );
}
