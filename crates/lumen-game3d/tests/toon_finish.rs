//! E4 gate: the toon finish layer in lumen-game3d's raster.
//!
//! A UV sphere (many flat faces, so the legacy continuous
//! term smears colours) rotates through 12 frames. Through
//! the layer the frames must be: twin-render byte-identical,
//! band-consistent (few distinct colours, strictly fewer
//! than the legacy path on the same frames), and line-stable
//! (the depth-break line mask tracks the geometry between
//! adjacent frames). Fixture-class gate: it evidences the
//! layer's mechanics and determinism, not finished artwork.

use lumen_game3d::anim::DrawItem;
use lumen_game3d::math::{Mat4, Vec3};
use lumen_game3d::raster::{self, Frame};
use lumen_game3d::spec::ToonFinish;
use std::collections::BTreeSet;

const W: usize = 320;
const H: usize = 240;
const FRAMES: usize = 12;

fn toon() -> ToonFinish {
    ToonFinish {
        ramp_low: 0.35,
        ramp_high: 0.70,
        // lumen-factory ToonConfig's #2a2438, as linear multipliers.
        shadow_tint: [0.165, 0.141, 0.220],
        highlight_tint: [1.0, 1.0, 1.0],
        rim_strength: 0.35,
    }
}

/// One sphere item: lat/long grid, positions shared, flat
/// shading comes from the face normal in the raster.
fn sphere(angle: f64, toon: Option<ToonFinish>) -> DrawItem {
    let (seg_u, seg_v) = (28usize, 18usize);
    let mut positions = Vec::new();
    for j in 0..=seg_v {
        let phi = std::f64::consts::PI * j as f64 / seg_v as f64;
        for i in 0..=seg_u {
            let theta = 2.0 * std::f64::consts::PI * i as f64 / seg_u as f64;
            let p = Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin());
            // Rotate around Y by `angle`, then place in view.
            let (c, s) = (angle.cos(), angle.sin());
            positions.push(Vec3::new(p.x * c + p.z * s, p.y, -p.x * s + p.z * c));
        }
    }
    let mut indices = Vec::new();
    let row = seg_u + 1;
    for j in 0..seg_v {
        for i in 0..seg_u {
            let a = (j * row + i) as u32;
            let b = a + 1;
            let c = a + row as u32;
            let d = c + 1;
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    DrawItem {
        positions,
        indices,
        color: [0.85, 0.45, 0.35, 1.0],
        toon,
    }
}

fn camera() -> (Mat4, Mat4) {
    let view = Mat4::look_at(
        Vec3::new(0.0, 0.4, 3.4),
        Vec3::new(0.0, 0.0, 0.0),
        Vec3::new(0.0, 1.0, 0.0),
    );
    let proj = Mat4::perspective(0.9, W as f64 / H as f64, 0.1, 100.0);
    (view, proj)
}

fn sequence(toon: Option<ToonFinish>) -> Vec<Frame> {
    let (view, proj) = camera();
    (0..FRAMES)
        .map(|f| {
            let item = sphere(f as f64 * 0.18, toon);
            raster::render(&[item], view, proj, W, H)
        })
        .collect()
}

fn distinct_colours(frame: &Frame) -> usize {
    frame
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2]])
        .collect::<BTreeSet<_>>()
        .len()
}

/// Line pixels are exactly the darkened shadow-tint colour
/// the line pass writes for this binding.
fn line_mask(frame: &Frame) -> Vec<bool> {
    let t = toon();
    let line = [
        (t.shadow_tint[0] * 0.3 * 255.0) as u8,
        (t.shadow_tint[1] * 0.3 * 255.0) as u8,
        (t.shadow_tint[2] * 0.3 * 255.0) as u8,
    ];
    frame
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .map(|p| [p[0], p[1], p[2]] == line)
        .collect()
}

fn jaccard(a: &[bool], b: &[bool]) -> f64 {
    let mut inter = 0usize;
    let mut union = 0usize;
    for (x, y) in a.iter().zip(b.iter()) {
        if *x && *y {
            inter += 1;
        }
        if *x || *y {
            union += 1;
        }
    }
    if union == 0 {
        1.0
    } else {
        inter as f64 / union as f64
    }
}

#[test]
fn toon_sequence_is_deterministic_banded_and_line_stable() {
    let frames = sequence(Some(toon()));
    let twin = sequence(Some(toon()));
    for (f, (a, b)) in frames.iter().zip(twin.iter()).enumerate() {
        assert_eq!(
            a.sha256_hex(),
            b.sha256_hex(),
            "frame {f} twin-render differs"
        );
        assert!(a.lit_pixels() > 1_000, "frame {f} is nearly empty");
    }

    // Band consistency: a toon frame's colours are countable
    // (3 bands x rim on/off + line + clear), and strictly
    // fewer than the legacy path's smear on the same frame.
    let legacy = sequence(None);
    for f in 0..FRAMES {
        let banded = distinct_colours(&frames[f]);
        let smeared = distinct_colours(&legacy[f]);
        assert!(
            banded <= 10,
            "frame {f}: {banded} distinct colours, expected a banded handful"
        );
        assert!(
            banded < smeared,
            "frame {f}: banded {banded} !< legacy {smeared}"
        );
    }

    // Line stability: the line mask exists and tracks the
    // rotating geometry between adjacent frames.
    let masks: Vec<Vec<bool>> = frames.iter().map(line_mask).collect();
    for f in 0..FRAMES {
        let count = masks[f].iter().filter(|&&m| m).count();
        assert!(count > 100, "frame {f}: only {count} line pixels");
    }
    for f in 0..FRAMES - 1 {
        let j = jaccard(&masks[f], &masks[f + 1]);
        assert!(
            j >= 0.5,
            "frames {f}..{}: line-mask Jaccard {j:.3} < 0.5",
            f + 1
        );
    }
}

#[test]
fn legacy_sequence_is_unchanged_shape() {
    // The legacy path still renders and carries no line
    // colour (nothing in it can produce the line tint: the
    // albedo and clear colour never quantize to it).
    let frames = sequence(None);
    for (f, frame) in frames.iter().enumerate() {
        assert!(frame.lit_pixels() > 1_000, "legacy frame {f} nearly empty");
        let lines = line_mask(frame).iter().filter(|&&m| m).count();
        assert_eq!(lines, 0, "legacy frame {f} grew {lines} line pixels");
    }
}

// ---------- spec -> world -> DrawItem plumbing ----------

use lumen_game3d::Game3dResult;
use lumen_game3d::world::{Assets, Sim};
struct NoAssets;
impl Assets for NoAssets {
    fn bytes(&self, path: &str) -> Game3dResult<Vec<u8>> {
        Err(lumen_game3d::Game3dError::missing_asset(path))
    }
}

fn plumbing_scene(toon_json: Option<&str>) -> String {
    let toon_field = match toon_json {
        Some(t) => format!(", \"toon\": {t}"),
        None => String::new(),
    };
    format!(
        r#"{{
          "format": "game3d/1", "kind": "scene", "id": "toon-room",
          "world": {{
            "background": [0.16, 0.15, 0.19],
            "sun": {{"dir": [0.4, 0.8, 0.45], "energy": 3.0}},
            "fill": {{"dir": [-0.5, 0.3, -0.6], "energy": 1.1}},
            "gravity": -18.0
          }},
          "pieces": [
            {{"name": "block", "geometry": {{"box": [2.0, 2.0, 2.0]}},
             "transform": {{"t": [0.0, 1.0, 0.0]}},
             "material": {{"albedo": [0.8, 0.4, 0.3], "roughness": 0.9, "emission": [0.0, 0.0, 0.0], "emission_strength": 0.0{toon_field}}},
             "collider": "box"}}
          ],
          "entities": [
            {{"id": "player", "transform": {{"t": [0.0, 0.0, 3.5]}},
             "components": [{{"type": "player"}}]}}
          ],
          "camera": {{"mode": "follow", "target": "player",
                     "offset": [0.0, 2.2, 5.0], "look_offset": [0.0, 1.2, 0.0],
                     "lerp": 0.25, "fov_y_deg": 55.0}}
        }}"#
    )
}

#[test]
fn spec_toon_binding_reaches_the_raster_items() {
    let doc = plumbing_scene(Some(
        r#"{"ramp_low": 0.35, "ramp_high": 0.7,
            "shadow_tint": [0.165, 0.141, 0.22],
            "highlight_tint": [1.0, 1.0, 1.0], "rim_strength": 0.35}"#,
    ));
    let sim = Sim::load(&doc, &[], &[], &[], &NoAssets).expect("toon scene loads");
    let (items, view, proj) = sim.render_frame(320, 240);
    let bound: Vec<_> = items.iter().filter(|i| i.toon.is_some()).collect();
    assert!(!bound.is_empty(), "no DrawItem carries the toon binding");
    assert_eq!(bound[0].toon, Some(toon()));
    // And the bound items render through the layer end to end.
    let frame = raster::render(&items, view, proj, 320, 240);
    assert!(frame.lit_pixels() > 100);

    // Without the field, nothing binds (legacy path).
    let plain =
        Sim::load(&plumbing_scene(None), &[], &[], &[], &NoAssets).expect("plain scene loads");
    let (items, _, _) = plain.render_frame(320, 240);
    assert!(items.iter().all(|i| i.toon.is_none()));
}

#[test]
fn spec_toon_binding_fails_closed() {
    let bad = plumbing_scene(Some(
        r#"{"ramp_low": 0.8, "ramp_high": 0.7,
            "shadow_tint": [0.165, 0.141, 0.22],
            "highlight_tint": [1.0, 1.0, 1.0], "rim_strength": 0.35}"#,
    ));
    assert!(
        Sim::load(&bad, &[], &[], &[], &NoAssets).is_err(),
        "ramp_low >= ramp_high must refuse at load"
    );
    let bad2 = plumbing_scene(Some(
        r#"{"ramp_low": 0.35, "ramp_high": 0.7,
            "shadow_tint": [1.5, 0.141, 0.22],
            "highlight_tint": [1.0, 1.0, 1.0], "rim_strength": 0.35}"#,
    ));
    assert!(
        Sim::load(&bad2, &[], &[], &[], &NoAssets).is_err(),
        "tint outside [0,1] must refuse at load"
    );
}
