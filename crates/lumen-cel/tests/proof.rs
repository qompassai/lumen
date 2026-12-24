//! The section-9 proof over the committed fixture: three
//! ellipsoid subjects (body / head / hair proxies) under
//! three cel materials, authored as the hand surface's
//! own documents (`lumen-cel-spec/1` + `lumen-cel-scene/1`)
//! and consumed here through the crate API — the fold-in
//! loop's render-and-census half. The binary half of the
//! loop is exercised by the seat record's probe.

use lumen_cel::census::{census_frame, census_png};
use lumen_cel::render::{RenderOptions, lit_share, render};
use lumen_cel::scene::CelScene;
use lumen_cel::spec::CelSpec;

fn fixture() -> (CelSpec, CelScene) {
    let spec_text = include_str!("fixtures/cel-fixture.spec.json");
    let scene_text = include_str!("fixtures/cel-fixture.scene.json");
    let spec = CelSpec::parse(spec_text).expect("fixture spec validates");
    let scene = CelScene::parse(scene_text, spec.materials.len()).expect("fixture scene validates");
    (spec, scene)
}

#[test]
fn fixture_frame_passes_the_section9_census_exactly() {
    let (spec, scene) = fixture();
    let frame = render(&scene, &spec, &RenderOptions::default()).expect("fixture renders");
    let report = census_frame(&frame, &spec, scene.background);
    assert!(
        report.pass,
        "fixture census must PASS; findings: {:?}",
        report.findings
    );
    // The intake-proof shape: 3 materials x 3 bands + the
    // outline ink = exactly 10 distinct subject values.
    assert_eq!(
        report.distinct_values, 10,
        "3 materials x 3 bands + ink; report: {report:?}"
    );
    for (name, present) in &report.bands_present {
        assert_eq!(*present, 3, "material {name} shows all three bands");
    }
    assert!(
        report.top8_share >= 0.95,
        "top-8 share {} >= 0.95",
        report.top8_share
    );
    // The same verdict over the delivered PNG bytes.
    let png = frame.to_png().expect("frame encodes");
    let png_report = census_png(&png, &spec, scene.background).expect("PNG censuses");
    assert!(png_report.pass);
    assert_eq!(png_report.distinct_values, 10);
}

#[test]
fn twin_renders_are_byte_identical() {
    let (spec, scene) = fixture();
    let a = render(&scene, &spec, &RenderOptions::default()).expect("render a");
    let b = render(&scene, &spec, &RenderOptions::default()).expect("render b");
    assert_eq!(a.rgba, b.rgba, "twin renders are byte-identical");
    assert_eq!(a.sha256_hex(), b.sha256_hex());
}

#[test]
fn the_hull_does_not_shadow_the_asset_and_the_trap_test_can_see_it() {
    let (spec, scene) = fixture();
    let on = render(&scene, &spec, &RenderOptions::default()).expect("hulls on");
    let off = render(
        &scene,
        &spec,
        &RenderOptions {
            hull: false,
            hull_in_shadow_pass: false,
        },
    )
    .expect("hulls off");
    let share_on = lit_share(&on, &spec, scene.background);
    let share_off = lit_share(&off, &spec, scene.background);
    assert!(
        share_off > 0.30,
        "the fixture is substantially lit without hulls: {share_off}"
    );
    assert!(
        share_on >= 0.8 * share_off,
        "lit share must not collapse with hulls on: on {share_on} vs off {share_off}"
    );
    // The planted control: hulls forced into the shadow
    // pass — the trap itself. The metric must see the
    // collapse, or the test above proves nothing.
    let trapped = render(
        &scene,
        &spec,
        &RenderOptions {
            hull: true,
            hull_in_shadow_pass: true,
        },
    )
    .expect("trapped render");
    let share_trapped = lit_share(&trapped, &spec, scene.background);
    assert!(
        share_trapped < 0.5 * share_off,
        "the planted trap collapses the lit share and the metric catches it: trapped {share_trapped} vs off {share_off}"
    );
}

#[test]
fn an_unmeasured_gain_is_refused_at_render_time() {
    let (mut spec, scene) = fixture();
    // The spec's stated raw maximum no longer matches the
    // scene's measurement: the gain discipline refuses.
    spec.raw_max = 0.80;
    spec.gain = 0.85 / 0.80;
    spec.validate().expect("the spec alone is self-consistent");
    let err = render(&scene, &spec, &RenderOptions::default()).unwrap_err();
    assert_eq!(err.code, "LMN-CEL-201");
}
