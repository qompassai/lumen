//! Trial for `lumen-multiplane/1` (OpenToonz adaptation
//! inventory section 2.6): the Route E MoonDeep exemplar's
//! plate stack, restaged through the shared construct.
//!
//! The per-title staging of record is the Route E
//! five-depth-band law (`environments-route-20261129/
//! ROUTE-DESIGN.md` section 2): bands back to front are
//! B0 sky (factor 0.00), B1 far (0.25), B2 mid (0.50),
//! B3 stage (1.00, the reference plane), B4 near (1.50),
//! under the scroll-rate law `rate(band) = base_rate *
//! factor(band)`. The MoonDeep exemplar package
//! (`exemplars/moondeep/`) declares four band plates —
//! `layers/far.png`, `layers/mid.png`, `layers/floor.png`
//! (the stage band), `layers/near.png` — at a 960x540 view;
//! B0 sky is absent there (a declared absence in the
//! route's terms). Its own staging holds the camera still
//! (pixel grammar) and exercises scroll only as layer
//! transforms, so the comparison here is against the band
//! law its package records, transposed to a camera move:
//! under a camera pan of D mm, each plate's screen shift
//! must be exactly `-factor * D` px at 1 px/mm.

use lumen_engine::multiplane::{
    canonical_bytes, freeze_scene, parse_scene, resolve, validate_document,
};
use serde_json::{Value, json};

/// The exemplar restaged: one pegbar, a 48 mm pan over
/// 24 frames at 12 fps, the four declared bands as layers
/// with the Route E factors.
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

#[test]
fn moondeep_band_stack_obeys_the_route_e_scroll_law() {
    let scene = validate_document(&restaged_doc()).expect("restaged scene validates");
    let at_start = resolve(&scene, 0).expect("resolves");
    let at_end = resolve(&scene, 24).expect("resolves");
    // The raster matches the exemplar's 960x540 view.
    assert_eq!((at_start.width_px, at_start.height_px), (960, 540));
    // Stack order is the band order, back to front.
    let names: Vec<&str> = at_start
        .placements
        .iter()
        .map(|placement| placement.name.as_str())
        .collect();
    assert_eq!(names, ["far", "mid", "stage", "near"]);
    // Scroll-rate law under a 48 mm pan at 1 px/mm:
    // shift(band) = -factor * 48 px, exactly.
    let expected = [-12.0, -24.0, -48.0, -72.0];
    for (z, shift) in expected.iter().enumerate() {
        let actual = at_end.placements[z].affine[4] - at_start.placements[z].affine[4];
        assert_eq!(actual, *shift, "band {z} shift");
        // No vertical drift under a horizontal pan.
        assert_eq!(
            at_end.placements[z].affine[5],
            at_start.placements[z].affine[5]
        );
    }
    // Mid-pan the reference plane (stage) has moved half
    // the pan: -24 px at frame 12.
    let at_mid = resolve(&scene, 12).expect("resolves");
    assert_eq!(
        at_mid.placements[2].affine[4] - at_start.placements[2].affine[4],
        -24.0
    );
}

#[test]
fn moondeep_restage_freezes_twin_identical() {
    let doc = restaged_doc();
    let first = freeze_scene(&doc).expect("freezes");
    let second = freeze_scene(&doc).expect("freezes again");
    assert_eq!(canonical_bytes(&first), canonical_bytes(&second));
    let bytes = serde_json::to_vec(&first).expect("serializes");
    let scene = parse_scene(&bytes).expect("frozen scene parses");
    assert!(scene.freeze_sha256.is_some());
    assert_eq!(
        resolve(&scene, 24).expect("resolves"),
        resolve(&scene, 24).expect("resolves again")
    );
}
