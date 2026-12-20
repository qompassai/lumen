//! Estate-added coverage for the surface SPEC-EXPORT names as
//! untested upstream: export/atlas/ZIP behaviour, the determinism
//! gate with its sentinel pair, and the codec primitives (PNG, JSON,
//! SHA-256) the export stands on.

use sprite_motion_core::export::{ExportType, Layout, Settings, measure, pack, safe_name};
use sprite_motion_core::freeze::{freeze_clip, freeze_hash, thaw_clip};
use sprite_motion_core::image::{Image, decode_png, encode_png};
use sprite_motion_core::json::{self, Value};
use sprite_motion_core::pose::{examples, make_clip, rest};
use sprite_motion_core::rig::{LayerImage, RigData};
use sprite_motion_core::sha256::{hex, sha256};

#[test]
fn sha256_vectors() {
    assert_eq!(
        hex(&sha256(b"")),
        "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
    );
    assert_eq!(
        hex(&sha256(b"abc")),
        "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
    );
    let long = vec![b'a'; 1_000_000];
    assert_eq!(
        hex(&sha256(&long)),
        "cdc76e5c9914fb9281a1c7e284d73e67f1809a48a497200e046d39ccc7112cd0"
    );
}

#[test]
fn js_number_formatting() {
    assert_eq!(json::js_number(100.0), "100");
    assert_eq!(json::js_number(-3.0), "-3");
    assert_eq!(json::js_number(0.5), "0.5");
    assert_eq!(json::js_number(42.0), "42");
    assert_eq!(json::js_number(1e21), "1e+21");
    assert_eq!(json::js_number(1e-7), "1e-7");
    assert_eq!(json::js_number(0.1), "0.1");
}

#[test]
fn json_roundtrip_and_pretty_shape() {
    let value = Value::Obj(vec![
        ("a".to_string(), Value::Num(1.0)),
        (
            "b".to_string(),
            Value::Arr(vec![
                Value::Bool(true),
                Value::Null,
                Value::Str("x\ny".to_string()),
            ]),
        ),
        ("c".to_string(), Value::Obj(vec![])),
    ]);
    let pretty = json::write_pretty(&value);
    assert!(pretty.starts_with("{\n  \"a\": 1,"));
    assert_eq!(json::parse(&pretty).unwrap(), value);
    assert_eq!(json::parse(&json::write_compact(&value)).unwrap(), value);
    assert!(json::parse("{} trailing").is_err());
    assert!(json::parse("[1,").is_err());
}

#[test]
fn png_roundtrip() {
    let mut image = Image::new(17, 9);
    for y in 0..9 {
        for x in 0..17 {
            let o = (y * 17 + x) * 4;
            image.data[o] = (x * 15) as u8;
            image.data[o + 1] = (y * 28) as u8;
            image.data[o + 2] = ((x + y) * 7) as u8;
            image.data[o + 3] = if (x + y) % 3 == 0 { 0 } else { 255 };
        }
    }
    let bytes = encode_png(&image);
    assert_eq!(&bytes[..8], &[137, 80, 78, 71, 13, 10, 26, 10]);
    let decoded = decode_png(&bytes, 1_000_000).unwrap();
    assert_eq!(decoded, image);
    // Encoding is deterministic.
    assert_eq!(encode_png(&image), bytes);
}

/// Build a PNG by hand with the crate's zlib wrapper, to exercise
/// decoder paths the encoder never produces (RGB, palette, grey).
fn hand_png(
    width: u32,
    height: u32,
    colour: u8,
    extra_chunks: &[(&str, Vec<u8>)],
    raw: &[u8],
) -> Vec<u8> {
    use sprite_motion_core::image::{crc32, zlib_store};
    let mut out = vec![137, 80, 78, 71, 13, 10, 26, 10];
    let chunk = |out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]| {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        out.extend_from_slice(kind);
        out.extend_from_slice(data);
        let mut crc_data = kind.to_vec();
        crc_data.extend_from_slice(data);
        out.extend_from_slice(&crc32(&crc_data).to_be_bytes());
    };
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&width.to_be_bytes());
    ihdr.extend_from_slice(&height.to_be_bytes());
    ihdr.push(8);
    ihdr.push(colour);
    ihdr.extend_from_slice(&[0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    for (kind, data) in extra_chunks {
        chunk(&mut out, kind.as_bytes().try_into().unwrap(), data);
    }
    chunk(&mut out, b"IDAT", &zlib_store(raw));
    chunk(&mut out, b"IEND", &[]);
    out
}

#[test]
fn png_decode_rgb_palette_grey() {
    // 2x1 RGB.
    let raw = [0, 255, 0, 0, 0, 255, 0];
    let png = hand_png(2, 1, 2, &[], &raw);
    let img = decode_png(&png, 1000).unwrap();
    assert_eq!(
        (img.data[0], img.data[1], img.data[2], img.data[3]),
        (255, 0, 0, 255)
    );
    assert_eq!(
        (img.data[4], img.data[5], img.data[6], img.data[7]),
        (0, 255, 0, 255)
    );
    // 2x1 palette with tRNS.
    let raw = [0, 0, 1];
    let png = hand_png(
        2,
        1,
        3,
        &[
            ("PLTE", vec![10, 20, 30, 200, 210, 220]),
            ("tRNS", vec![128]),
        ],
        &raw,
    );
    let img = decode_png(&png, 1000).unwrap();
    assert_eq!((img.data[0], img.data[3]), (10, 128));
    assert_eq!((img.data[4], img.data[7]), (200, 255));
    // 1x2 grey, second row filtered with Up (type 2): stored byte is delta.
    let raw = [0, 100, 2, 50];
    let png = hand_png(1, 2, 0, &[], &raw);
    let img = decode_png(&png, 1000).unwrap();
    assert_eq!(img.data[3], 255);
    assert_eq!(img.data[0], 100);
    assert_eq!(img.data[4], 150);
}

#[test]
fn safe_name_rules() {
    assert_eq!(safe_name("Walk Cycle!"), "Walk_Cycle_");
    assert_eq!(safe_name("..hidden"), "hidden");
    assert_eq!(safe_name("!!!"), "_");
    assert_eq!(safe_name(""), "clip");
    assert_eq!(safe_name("a/b"), "a_b");
    assert_eq!(safe_name("café au lait"), "café_au_lait");
    assert_eq!(safe_name("Run"), "Run");
    assert_eq!(safe_name("a--b__c.d"), "a--b__c.d");
}

#[test]
fn measure_layouts() {
    let a = make_clip("A", 24.0, vec![rest(); 5]);
    let b = make_clip("B", 24.0, vec![rest(); 3]);
    let s = Settings {
        w: 32,
        h: 32,
        padding: 2,
        ..Settings::default()
    };
    let m = measure(&[a.clone(), b.clone()], &s);
    assert_eq!(
        (m.count, m.cols, m.rows, m.width, m.height),
        (8, 5, 2, 180, 72)
    );
    let grid = Settings {
        layout: Layout::Grid,
        columns: 4,
        ..s
    };
    let m = measure(&[a, b], &grid);
    assert_eq!(
        (m.count, m.cols, m.rows, m.width, m.height),
        (8, 4, 2, 144, 72)
    );
}

/// A synthetic character: blocky T-pose-ish figure on transparency.
fn character_rig() -> RigData {
    let mut image = Image::new(80, 160);
    let mut fill = |x0: usize, x1: usize, y0: usize, y1: usize, rgba: [u8; 4]| {
        for y in y0..y1 {
            for x in x0..x1 {
                let o = (y * 80 + x) * 4;
                image.data[o..o + 4].copy_from_slice(&rgba);
            }
        }
    };
    fill(30, 50, 10, 35, [220, 180, 150, 255]); // head
    fill(25, 55, 35, 85, [60, 90, 200, 255]); // torso
    fill(5, 25, 40, 90, [200, 80, 60, 255]); // left arm
    fill(55, 75, 40, 90, [200, 80, 60, 255]); // right arm
    fill(28, 40, 85, 150, [40, 40, 90, 255]); // left leg
    fill(42, 54, 85, 150, [40, 40, 90, 255]); // right leg
    let layer = LayerImage {
        part: 0,
        image: image.clone(),
    };
    RigData::from_art(&image, &[layer], Vec::new(), None, &[]).expect("rig builds")
}

#[test]
fn infer_smoke() {
    let rig = character_rig();
    assert_eq!(rig.joints.len(), 19);
    assert!(rig.joints[0].y < rig.joints[13].y, "pelvis above ankle");
    assert!(!rig.meshes.is_empty(), "meshes built");
    let labels = rig.labels.iter().filter(|&&g| g != 0).count();
    assert!(labels > 1000, "segmentation labelled the figure: {labels}");
}

fn export_settings(export_type: ExportType) -> Settings {
    Settings {
        w: 48,
        h: 48,
        padding: 2,
        pixel: true,
        columns: 8,
        layout: Layout::Rows,
        export_type,
    }
}

#[test]
fn pack_atlas_structure_and_determinism() {
    let rig = character_rig();
    let people = examples();
    let clips = vec![people[2].clone(), people[3].clone()]; // Run 14, Jump 30
    let s = export_settings(ExportType::All);
    let out = pack(&rig, &clips, &clips, "My Project", "Tester", &s).expect("pack");
    assert_eq!(out.zip_name, "My_Project.zip");
    assert_eq!(out.frames.len(), 44);
    assert_eq!(out.frames[0].filename, "frames/01_Run/0001.png");
    assert_eq!(out.frames[14].filename, "frames/02_Jump/0001.png");
    assert_eq!(out.frames[0].duration, 42, "24 fps -> 42 ms");
    assert_eq!((out.frames[0].x, out.frames[0].y), (2, 2), "padding offset");
    assert_eq!(out.frames[14].y, 54, "second row origin");
    assert_eq!(out.tags.len(), 2);
    assert_eq!((out.tags[0].from, out.tags[0].to), (0, 13));
    assert_eq!((out.tags[1].from, out.tags[1].to), (14, 43));

    let atlas = json::parse(&out.atlas_json).unwrap();
    let meta = atlas.get("meta").unwrap();
    assert_eq!(meta.get("app").unwrap().as_str(), Some("OpenSprite"));
    assert_eq!(meta.get("character").unwrap().as_str(), Some("Tester"));
    assert_eq!(meta.get("image").unwrap().as_str(), Some("spritesheet.png"));
    assert_eq!(meta.get("padding").unwrap().as_f64(), Some(2.0));
    // Entry order: frames..., spritesheet.png, atlas.json.
    let names: Vec<&str> = out.files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names.len(), 46);
    assert_eq!(names[44], "spritesheet.png");
    assert_eq!(names[45], "atlas.json");
    // ZIP: local header signature, stored method.
    assert_eq!(&out.zip[..4], &[0x50, 0x4b, 0x03, 0x04]);
    assert_eq!(&out.zip[8..10], &[0, 0]);

    // Determinism gate: the same project packs to identical bytes.
    let again = pack(&rig, &clips, &clips, "My Project", "Tester", &s).expect("pack again");
    assert_eq!(again.zip, out.zip, "zip bytes identical across runs");
    assert_eq!(again.atlas_json, out.atlas_json);
}

#[test]
fn pack_frames_and_sheet_types() {
    let rig = character_rig();
    let people = examples();
    let clips = vec![people[2].clone()];
    let frames_only = pack(
        &rig,
        &clips,
        &clips,
        "P",
        "Tester",
        &export_settings(ExportType::Frames),
    )
    .unwrap();
    assert!(frames_only.sheet.is_none());
    assert!(
        frames_only
            .files
            .iter()
            .all(|(n, _)| n != "spritesheet.png")
    );
    let atlas = json::parse(&frames_only.atlas_json).unwrap();
    let meta = atlas.get("meta").unwrap();
    assert_eq!(meta.get("image"), Some(&Value::Null));
    assert_eq!(meta.get("padding").unwrap().as_f64(), Some(0.0));
    let size = meta.get("size").unwrap();
    assert_eq!(size.get("w").unwrap().as_f64(), Some(48.0));
    assert!(frames_only.frames.iter().all(|f| f.x == 0 && f.y == 0));

    let sheet_only = pack(
        &rig,
        &clips,
        &clips,
        "P",
        "Tester",
        &export_settings(ExportType::Sheet),
    )
    .unwrap();
    let names: Vec<&str> = sheet_only.files.iter().map(|(n, _)| n.as_str()).collect();
    assert_eq!(names, ["spritesheet.png", "atlas.json"]);
    // Atlas filenames still name the absent per-frame paths.
    assert_eq!(sheet_only.frames[0].filename, "frames/01_Run/0001.png");
}

#[test]
fn pack_limits() {
    let rig = character_rig();
    let big = make_clip("Big", 24.0, vec![rest(); 3600]);
    let s = Settings {
        w: 2048,
        h: 2048,
        export_type: ExportType::All,
        ..Settings::default()
    };
    let err = pack(
        &rig,
        std::slice::from_ref(&big),
        std::slice::from_ref(&big),
        "P",
        "T",
        &s,
    )
    .unwrap_err();
    assert!(err.to_string().contains("Sheet too large"), "{err}");
    let s = Settings {
        w: 256,
        h: 256,
        export_type: ExportType::Frames,
        ..Settings::default()
    };
    let err = pack(
        &rig,
        std::slice::from_ref(&big),
        std::slice::from_ref(&big),
        "P",
        "T",
        &s,
    )
    .unwrap_err();
    assert!(err.to_string().contains("fewer clips"), "{err}");
}

#[test]
fn freeze_sentinel_pair() {
    // Golden fixture: freeze -> thaw -> freeze is byte-identical.
    let golden = examples().remove(2); // Run
    let frozen = freeze_clip(&golden);
    let thawed = thaw_clip(&frozen).expect("thaw");
    assert_eq!(thawed, golden);
    assert_eq!(freeze_clip(&thawed), frozen);
    assert_eq!(freeze_hash(&thawed), freeze_hash(&golden));

    // FAIL sentinel: a clip with two frames emitted in the wrong
    // order must NOT match the golden form — a determinism harness
    // comparing the two flags the mismatch.
    let mut reordered = golden.clone();
    reordered.frames.swap(0, 1);
    assert_ne!(freeze_clip(&reordered), frozen);
    assert_ne!(freeze_hash(&reordered), freeze_hash(&golden));

    // And the exported bytes differ too.
    let rig = character_rig();
    let s = export_settings(ExportType::All);
    let a = pack(
        &rig,
        std::slice::from_ref(&golden),
        std::slice::from_ref(&golden),
        "P",
        "T",
        &s,
    )
    .unwrap();
    let golden2 = examples().remove(2);
    let b = pack(&rig, &[golden2], &[examples().remove(2)], "P", "T", &s).unwrap();
    assert_eq!(a.zip, b.zip, "same clip, same export bytes");
    let c = pack(&rig, &[reordered], &[golden], "P", "T", &s).unwrap();
    assert_ne!(c.zip, a.zip, "reordered frames change the export");
}
