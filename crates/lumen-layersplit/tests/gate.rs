//! Gate tests for lumen-layersplit: validation happy paths, adversarial
//! validation failures, and the planted-control exposure audits.
//!
//! The planted controls are the point: a synthetic set whose back layer is
//! deliberately NOT completed under the right arm must FAIL the audit by
//! exactly the planted pixel count, and its completed twin must PASS.
//! A synthetic set not completed under the face must fail the head-group
//! audit by its planted count.

use std::collections::BTreeMap;
use std::path::Path;

use lumen_layersplit::{TAXONOMY, audit, validate};
use sha2::{Digest, Sha256};

const W: u32 = 100;
const H: u32 = 80;

fn rect(mask: &mut [bool], x: u32, y: u32, rw: u32, rh: u32) {
    for yy in y..y + rh {
        for xx in x..x + rw {
            mask[(yy * W + xx) as usize] = true;
        }
    }
}

fn blank() -> Vec<bool> {
    vec![false; (W * H) as usize]
}

struct LayerMasks {
    visible: Vec<bool>,
    completed: Vec<bool>,
}

/// Which part the back layer (hair_back) deliberately fails to complete
/// under. `None` = the completed twin.
#[derive(Clone, Copy, PartialEq)]
enum Plant {
    None,
    Arm,
    Face,
}

fn build_masks(plant: Plant) -> (Vec<bool>, BTreeMap<String, LayerMasks>) {
    let mut silhouette = blank();
    rect(&mut silhouette, 10, 10, 80, 50);

    let mut face_v = blank();
    rect(&mut face_v, 40, 10, 20, 10);
    let mut arm_v = blank();
    rect(&mut arm_v, 70, 20, 12, 30);
    let mut clothes_v = blank();
    rect(&mut clothes_v, 30, 20, 40, 40);

    let mut hair_v = silhouette.clone();
    for m in [&face_v, &arm_v, &clothes_v] {
        for (hv, &o) in hair_v.iter_mut().zip(m.iter()) {
            if o {
                *hv = false;
            }
        }
    }

    // hair_back completed: the whole silhouette in the twin; in a planted
    // set, the silhouette minus the planted part's visible footprint.
    let mut hair_c = silhouette.clone();
    if plant == Plant::Arm {
        for (hc, &o) in hair_c.iter_mut().zip(arm_v.iter()) {
            if o {
                *hc = false;
            }
        }
    }
    if plant == Plant::Face {
        for (hc, &o) in hair_c.iter_mut().zip(face_v.iter()) {
            if o {
                *hc = false;
            }
        }
    }

    let mut map: BTreeMap<String, LayerMasks> = BTreeMap::new();
    for name in TAXONOMY {
        map.insert(
            name.to_string(),
            LayerMasks {
                visible: blank(),
                completed: blank(),
            },
        );
    }
    map.get_mut("hair_back").unwrap().visible = hair_v;
    map.get_mut("hair_back").unwrap().completed = hair_c;
    map.get_mut("face").unwrap().visible = face_v.clone();
    map.get_mut("face").unwrap().completed = face_v;
    map.get_mut("arm_r").unwrap().visible = arm_v.clone();
    map.get_mut("arm_r").unwrap().completed = arm_v;
    map.get_mut("clothes").unwrap().visible = clothes_v.clone();
    map.get_mut("clothes").unwrap().completed = clothes_v;
    (silhouette, map)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let d = Sha256::digest(bytes);
    d.iter().map(|b| format!("{b:02x}")).collect()
}

fn count(mask: &[bool]) -> u64 {
    mask.iter().filter(|&&b| b).count() as u64
}

fn bbox_of(mask: &[bool]) -> Option<[u32; 4]> {
    let (mut min_x, mut min_y) = (u32::MAX, u32::MAX);
    let (mut max_x, mut max_y) = (0, 0);
    let mut any = false;
    for y in 0..H {
        for x in 0..W {
            if mask[(y * W + x) as usize] {
                any = true;
                min_x = min_x.min(x);
                min_y = min_y.min(y);
                max_x = max_x.max(x);
                max_y = max_y.max(y);
            }
        }
    }
    if any {
        Some([min_x, min_y, max_x - min_x + 1, max_y - min_y + 1])
    } else {
        None
    }
}

fn write_png_rgba(path: &Path, rgb: [u8; 3], alpha: &[bool]) {
    let mut img = image::RgbaImage::new(W, H);
    for (i, px) in img.pixels_mut().enumerate() {
        *px = image::Rgba([rgb[0], rgb[1], rgb[2], if alpha[i] { 255 } else { 0 }]);
    }
    img.save(path).unwrap();
}

fn write_png_luma(path: &Path, mask: &[bool]) {
    let mut img = image::GrayImage::new(W, H);
    for (i, px) in img.pixels_mut().enumerate() {
        *px = image::Luma([if mask[i] { 255 } else { 0 }]);
    }
    img.save(path).unwrap();
}

/// Write a full artefact set; returns the manifest value so tests can
/// mutate it before writing (adversarial cases rewrite the file after).
fn write_set(dir: &Path, silhouette: &[bool], map: &BTreeMap<String, LayerMasks>) -> serde_json::Value {
    std::fs::create_dir_all(dir.join("masks")).unwrap();
    write_png_rgba(&dir.join("input.png"), [200, 200, 200], silhouette);
    let input_bytes = std::fs::read(dir.join("input.png")).unwrap();

    let mut layers = Vec::new();
    for (z, name) in TAXONOMY.iter().enumerate() {
        let lm = &map[*name];
        let file = format!("{name}.png");
        let mask_file = format!("masks/{name}.png");
        let hue = (z as u8) * 17;
        write_png_rgba(&dir.join(&file), [hue, 100, 150], &lm.completed);
        write_png_luma(&dir.join(&mask_file), &lm.visible);
        layers.push(serde_json::json!({
            "name": name,
            "z": z,
            "file": file,
            "sha256": sha256_hex(&std::fs::read(dir.join(&file)).unwrap()),
            "mask_file": mask_file,
            "mask_sha256": sha256_hex(&std::fs::read(dir.join(&mask_file)).unwrap()),
            "visible_px": count(&lm.visible),
            "completed_px": count(&lm.completed),
            "bbox": bbox_of(&lm.completed),
        }));
    }
    let manifest = serde_json::json!({
        "format": "layersplit/1",
        "input": {
            "file": "input.png",
            "sha256": sha256_hex(&input_bytes),
            "width": W,
            "height": H,
        },
        "canvas": {"width": W, "height": H},
        "silhouette_source": "input_alpha",
        "silhouette_px": count(silhouette),
        "face_source": "prior",
        "constants": {},
        "artefacts": {},
        "layers": layers,
    });
    std::fs::write(
        dir.join("layersplit.json"),
        serde_json::to_string_pretty(&manifest).unwrap(),
    )
    .unwrap();
    manifest
}

fn rewrite_manifest(dir: &Path, manifest: &serde_json::Value) {
    std::fs::write(
        dir.join("layersplit.json"),
        serde_json::to_string_pretty(manifest).unwrap(),
    )
    .unwrap();
}

fn subject<'a>(report: &'a lumen_layersplit::AuditReport, name: &str) -> &'a lumen_layersplit::SubjectResult {
    report.subjects.iter().find(|s| s.subject == name).unwrap()
}

fn exposed_at(s: &lumen_layersplit::SubjectResult, dx: i32, dy: i32) -> u64 {
    s.displacements
        .iter()
        .find(|d| d.dx == dx && d.dy == dy)
        .unwrap()
        .exposed_px
}

// ---- validation: happy paths ----

#[test]
fn completed_twin_validates() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    write_set(dir.path(), &sil, &map);
    let m = validate(dir.path()).expect("twin must validate");
    assert_eq!(m.silhouette_px, 80 * 50);
}

#[test]
fn planted_set_still_validates_as_a_partition() {
    // The planted defect is missing completion, not a broken partition:
    // validate passes, the audit is what must catch it.
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::Arm);
    write_set(dir.path(), &sil, &map);
    validate(dir.path()).expect("planted set is a valid partition");
}

// ---- audit: planted controls ----

#[test]
fn completed_twin_passes_audit() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    write_set(dir.path(), &sil, &map);
    let report = audit(dir.path()).expect("audit runs");
    assert!(report.pass, "twin must pass: {report:?}");
    for s in &report.subjects {
        assert_eq!(s.worst_exposed_px, 0, "{} must expose nothing", s.subject);
    }
}

#[test]
fn planted_uncompleted_arm_fails_by_the_planted_count() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::Arm);
    write_set(dir.path(), &sil, &map);
    let report = audit(dir.path()).expect("audit runs");
    assert!(!report.pass, "planted set must fail the audit");
    let arm = subject(&report, "arm_r");
    assert!(!arm.pass);
    // Planted hole = the arm's whole visible footprint (12x30 = 360 px)
    // left uncompleted in hair_back. At +24x the arm's own translated
    // mask no longer overlaps its footprint: all 360 px are exposed.
    assert_eq!(exposed_at(arm, 24, 0), 360);
    // At +8x the translated arm still covers 4 of its 12 columns:
    // exposed = (12-4) * 30 = 240.
    assert_eq!(exposed_at(arm, 8, 0), 240);
    // At -24x nothing of the footprint is self-covered: 360 exposed.
    assert_eq!(exposed_at(arm, -24, 0), 360);
    // At +24y the arm covers its top 6 rows itself: (30-6)*12 = 288.
    assert_eq!(exposed_at(arm, 0, 24), 288);
    assert_eq!(arm.worst_exposed_px, 360);
    // Other subjects are unaffected by the arm plant.
    assert!(subject(&report, "head_group").pass);
    assert!(subject(&report, "arm_l").pass);
}

#[test]
fn planted_uncompleted_face_fails_head_group_by_the_planted_count() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::Face);
    write_set(dir.path(), &sil, &map);
    let report = audit(dir.path()).expect("audit runs");
    assert!(!report.pass);
    let head = subject(&report, "head_group");
    assert!(!head.pass);
    // Face footprint is 20x10 = 200 px. At +16x the group still covers
    // its rightmost 4 columns itself: exposed = (20-4)*10 = 160.
    assert_eq!(exposed_at(head, 16, 0), 160);
    assert_eq!(exposed_at(head, -16, 0), 160);
    // hair_front alone is empty, so it stays clean.
    assert!(subject(&report, "hair_front").pass);
}

// ---- validation: adversarial ----

#[test]
fn wrong_format_tag_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    let mut m = write_set(dir.path(), &sil, &map);
    m["format"] = serde_json::json!("layersplit/2");
    rewrite_manifest(dir.path(), &m);
    assert!(validate(dir.path()).is_err());
}

#[test]
fn wrong_taxonomy_name_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    let mut m = write_set(dir.path(), &sil, &map);
    m["layers"][4]["name"] = serde_json::json!("torso");
    rewrite_manifest(dir.path(), &m);
    assert!(validate(dir.path()).is_err());
}

#[test]
fn swapped_z_order_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    let mut m = write_set(dir.path(), &sil, &map);
    m["layers"][1]["z"] = serde_json::json!(2);
    m["layers"][2]["z"] = serde_json::json!(1);
    rewrite_manifest(dir.path(), &m);
    assert!(validate(dir.path()).is_err());
}

#[test]
fn missing_layer_file_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    write_set(dir.path(), &sil, &map);
    std::fs::remove_file(dir.path().join("clothes.png")).unwrap();
    assert!(validate(dir.path()).is_err());
}

#[test]
fn sha256_mismatch_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    write_set(dir.path(), &sil, &map);
    // Replace a layer PNG with a different valid PNG; hash must catch it.
    let mut other = blank();
    rect(&mut other, 0, 0, 5, 5);
    write_png_rgba(&dir.path().join("clothes.png"), [1, 2, 3], &other);
    let err = validate(dir.path()).unwrap_err();
    assert!(err.to_string().contains("sha256"), "got: {err}");
}

#[test]
fn canvas_mismatch_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    let mut m = write_set(dir.path(), &sil, &map);
    // Write a 50x40 clothes.png and give the manifest its true hash:
    // only the canvas check can catch this.
    let small = image::RgbaImage::new(50, 40);
    small.save(dir.path().join("clothes.png")).unwrap();
    let bytes = std::fs::read(dir.path().join("clothes.png")).unwrap();
    m["layers"][4]["sha256"] = serde_json::json!(sha256_hex(&bytes));
    rewrite_manifest(dir.path(), &m);
    let err = validate(dir.path()).unwrap_err();
    assert!(err.to_string().contains("canvas"), "got: {err}");
}

#[test]
fn overlapping_visible_masks_fail() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, mut map) = build_masks(Plant::None);
    // Give arm_l one pixel of the clothes footprint.
    let idx = (30 * W + 40) as usize;
    map.get_mut("arm_l").unwrap().visible[idx] = true;
    map.get_mut("arm_l").unwrap().completed[idx] = true;
    // Keep hair_back consistent is unnecessary: the overlap check fires.
    write_set(dir.path(), &sil, &map);
    let err = validate(dir.path()).unwrap_err();
    assert!(err.to_string().contains("overlap"), "got: {err}");
}

#[test]
fn silhouette_hole_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, mut map) = build_masks(Plant::None);
    // Un-own one silhouette pixel from hair_back.
    let idx = (15 * W + 15) as usize;
    assert!(map["hair_back"].visible[idx]);
    map.get_mut("hair_back").unwrap().visible[idx] = false;
    write_set(dir.path(), &sil, &map);
    let err = validate(dir.path()).unwrap_err();
    assert!(err.to_string().contains("silhouette"), "got: {err}");
}

#[test]
fn visible_outside_silhouette_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, mut map) = build_masks(Plant::None);
    let idx = 0; // origin pixel (0, 0), outside the silhouette rect
    map.get_mut("accessory").unwrap().visible[idx] = true;
    map.get_mut("accessory").unwrap().completed[idx] = true;
    write_set(dir.path(), &sil, &map);
    assert!(validate(dir.path()).is_err());
}

#[test]
fn visible_not_subset_of_completed_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, mut map) = build_masks(Plant::None);
    // A visible clothes pixel whose completed mask is cleared.
    let idx = (30 * W + 40) as usize;
    map.get_mut("clothes").unwrap().completed[idx] = false;
    write_set(dir.path(), &sil, &map);
    let err = validate(dir.path()).unwrap_err();
    assert!(err.to_string().contains("not a subset"), "got: {err}");
}

#[test]
fn wrong_visible_px_count_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    let mut m = write_set(dir.path(), &sil, &map);
    m["layers"][4]["visible_px"] = serde_json::json!(999_999);
    rewrite_manifest(dir.path(), &m);
    assert!(validate(dir.path()).is_err());
}

#[test]
fn wrong_silhouette_px_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    let mut m = write_set(dir.path(), &sil, &map);
    m["silhouette_px"] = serde_json::json!(123);
    rewrite_manifest(dir.path(), &m);
    assert!(validate(dir.path()).is_err());
}

#[test]
fn path_traversal_in_manifest_fails() {
    let dir = tempfile::tempdir().unwrap();
    let (sil, map) = build_masks(Plant::None);
    let mut m = write_set(dir.path(), &sil, &map);
    m["layers"][0]["file"] = serde_json::json!("../escape.png");
    rewrite_manifest(dir.path(), &m);
    assert!(validate(dir.path()).is_err());
}
