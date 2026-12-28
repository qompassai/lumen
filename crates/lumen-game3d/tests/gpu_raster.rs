#![cfg(feature = "gpu")]
//! P6 gate: the GPU raster path for lumen-game3d, differentially
//! against the CPU proof raster (the oracle) on the E4 fixture
//! sequence — UV sphere, 12 frames rotating 0.18 rad/frame,
//! 320x240. Fixture-class gate: it evidences the GPU path's
//! mechanics and determinism, not finished artwork.

use lumen_game3d::anim::DrawItem;
use lumen_game3d::gpu::GpuRenderer;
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
        shadow_tint: [0.165, 0.141, 0.220],
        highlight_tint: [1.0, 1.0, 1.0],
        rim_strength: 0.35,
    }
}

fn sphere(angle: f64, toon: Option<ToonFinish>) -> DrawItem {
    let (seg_u, seg_v) = (28usize, 18usize);
    let mut positions = Vec::new();
    for j in 0..=seg_v {
        let phi = std::f64::consts::PI * j as f64 / seg_v as f64;
        for i in 0..=seg_u {
            let theta = 2.0 * std::f64::consts::PI * i as f64 / seg_u as f64;
            let p = Vec3::new(phi.sin() * theta.cos(), phi.cos(), phi.sin() * theta.sin());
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

fn cpu_sequence(toon: Option<ToonFinish>) -> Vec<Frame> {
    let (view, proj) = camera();
    (0..FRAMES)
        .map(|f| raster::render(&[sphere(f as f64 * 0.18, toon)], view, proj, W, H))
        .collect()
}

fn gpu_sequence(gpu: &GpuRenderer, toon: Option<ToonFinish>) -> Vec<Frame> {
    let (view, proj) = camera();
    (0..FRAMES)
        .map(|f| {
            gpu.render(&[sphere(f as f64 * 0.18, toon)], view, proj, W, H)
                .expect("gpu render")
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

fn pixel_agreement(a: &Frame, b: &Frame) -> f64 {
    let same = a
        .rgb
        .as_chunks::<3>()
        .0
        .iter()
        .zip(b.rgb.as_chunks::<3>().0.iter())
        .filter(|(x, y)| x == y)
        .count();
    same as f64 / (a.width * a.height) as f64
}

#[test]
fn gpu_toon_sequence_matches_cpu_oracle_mechanically() {
    let gpu = GpuRenderer::new().expect("gpu renderer opens");
    eprintln!("P6 adapter: {}", gpu.adapter_name());

    let cpu_toon = cpu_sequence(Some(toon()));
    let cpu_legacy = cpu_sequence(None);
    let gpu_toon = gpu_sequence(&gpu, Some(toon()));
    let gpu_legacy = gpu_sequence(&gpu, None);

    // GPU twin-run determinism: the whole sequence, rendered
    // again, is byte-identical frame by frame.
    let twin = gpu_sequence(&gpu, Some(toon()));
    for f in 0..FRAMES {
        assert_eq!(
            gpu_toon[f].sha256_hex(),
            twin[f].sha256_hex(),
            "gpu frame {f} twin-render differs"
        );
    }

    // Differential vs the CPU oracle: same band census family,
    // measured agreement reported, not adjectived.
    for f in 0..FRAMES {
        let g = distinct_colours(&gpu_toon[f]);
        let c = distinct_colours(&cpu_toon[f]);
        let gl = distinct_colours(&gpu_legacy[f]);
        let cl = distinct_colours(&cpu_legacy[f]);
        let agree = pixel_agreement(&gpu_toon[f], &cpu_toon[f]);
        eprintln!(
            "P6 frame {f}: gpu_toon_colours={g} cpu_toon_colours={c} \
             gpu_legacy_colours={gl} cpu_legacy_colours={cl} \
             gpu_cpu_pixel_agreement={agree:.4} gpu_hash={}",
            gpu_toon[f].sha256_hex()
        );
        assert!(g <= 10, "gpu frame {f}: {g} distinct colours, not banded");
        assert!(
            g < gl,
            "gpu frame {f}: banded {g} !< legacy {gl} on the gpu path"
        );
        assert!(
            agree >= 0.90,
            "gpu frame {f}: pixel agreement with cpu oracle {agree:.4} < 0.90"
        );
        assert!(
            gpu_toon[f].lit_pixels() > 1_000,
            "gpu frame {f} nearly empty"
        );
    }

    // Line pass on the GPU path: mask present, tracks geometry.
    let masks: Vec<Vec<bool>> = gpu_toon.iter().map(line_mask).collect();
    for f in 0..FRAMES {
        let count = masks[f].iter().filter(|&&m| m).count();
        eprintln!("P6 frame {f}: gpu line pixels={count}");
        assert!(count > 100, "gpu frame {f}: only {count} line pixels");
    }
    for f in 0..FRAMES - 1 {
        let j = jaccard(&masks[f], &masks[f + 1]);
        eprintln!("P6 frames {f}..{}: gpu line Jaccard {j:.3}", f + 1);
        assert!(j >= 0.5, "gpu frames {f}..{}: Jaccard {j:.3} < 0.5", f + 1);
    }

    // Legacy on the GPU path: no line pixels, continuous smear.
    for (f, frame) in gpu_legacy.iter().enumerate() {
        let lines = line_mask(frame).iter().filter(|&&m| m).count();
        assert_eq!(lines, 0, "gpu legacy frame {f} grew {lines} line pixels");
        assert!(
            frame.lit_pixels() > 1_000,
            "gpu legacy frame {f} nearly empty"
        );
    }
}
