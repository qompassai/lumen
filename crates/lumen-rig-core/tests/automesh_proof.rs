//! Real-part proof for the alpha-grid auto-mesher: three real
//! in-tree part images, decoded from PNG, meshed by default
//! fill, with their vertex/index counts printed for the
//! commission record. The images are the Seraphine sprite
//! fixtures used elsewhere in this tree (lumen-factory's
//! sprite-sheet frame and lumen-shell's fullbody sheet); the
//! third input is the frame's top half — the face region —
//! meshed at the face class, the way a split part would
//! arrive.

use std::path::PathBuf;

use lumen_rig_core::automesh::{MAX_AUTO_VERTICES, PartClass, auto_mesh};

fn alpha_of(path: &PathBuf) -> (Vec<u8>, u32, u32) {
    let img = image::open(path)
        .unwrap_or_else(|e| panic!("decode {}: {e}", path.display()))
        .to_rgba8();
    let (w, h) = img.dimensions();
    let alpha: Vec<u8> = img.pixels().map(|p| p[3]).collect();
    (alpha, w, h)
}

fn check(name: &str, alpha: &[u8], w: u32, h: u32, class: PartClass) {
    let mesh = auto_mesh(alpha, w, h, class)
        .unwrap_or_else(|| panic!("{name}: real part produced no mesh"));
    println!(
        "PROOF {name}: class={class:?} spacing={} bbox={:?} vertices={} indices={} triangles={}",
        mesh.spacing,
        mesh.bbox,
        mesh.vertices.len(),
        mesh.indices.len(),
        mesh.indices.len() / 3
    );
    assert!(mesh.vertices.len() <= MAX_AUTO_VERTICES);
    assert_eq!(mesh.indices.len() % 3, 0);
    assert!(!mesh.vertices.is_empty());
}

#[test]
fn real_parts_auto_mesh() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let frame_path =
        root.join("crates/lumen-factory/tests/fixtures/seraphine_sprite_sheet_frame.png");
    let sheet_path =
        root.join("crates/lumen-shell/tests/fixtures/project/assets/seraphine_sheet_fullbody.png");

    let (frame, fw, fh) = alpha_of(&frame_path);
    check("seraphine frame (full)", &frame, fw, fh, PartClass::Default);

    // The frame's top half: the face region as its own part.
    let half_h = fh / 2;
    let top: Vec<u8> = frame[..(fw * half_h) as usize].to_vec();
    check(
        "seraphine frame (face crop)",
        &top,
        fw,
        half_h,
        PartClass::Face,
    );

    let (sheet, sw, sh) = alpha_of(&sheet_path);
    check(
        "seraphine fullbody sheet",
        &sheet,
        sw,
        sh,
        PartClass::Default,
    );
}
