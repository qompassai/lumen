//! Shared fixture IO for the lumen-pixels batteries. Each test
//! crate compiles this module independently and uses a subset of
//! it, so unused-item warnings are structural, not a defect.
#![allow(dead_code)]
//!
//! Fixture text format (shared with the Lua oracle driver that
//! produced the goldens): first line `W H`, then `H` rows of `W`
//! space-separated `RRGGBBAA` hex tokens. Golden files add a
//! second line `MINX MINY` (the rotation offsets, printed with
//! `%.17g` so they round-trip to the exact `f64`).

use lumen_pixels::{Rgba, RgbaImage};
use std::path::PathBuf;

pub const FIXTURES: [&str; 6] = [
    "f1_diag_edge",
    "f2_clusters",
    "f3_checkerboard",
    "f4_sparse",
    "f5_gradient",
    "f6_staircase",
];

pub const ANGLES: [&str; 9] = ["0", "15", "30", "45", "90", "137", "180", "270", "359"];

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("fixtures")
}

fn parse_rows(text: &str, mut lines: std::str::Lines<'_>) -> RgbaImage {
    let dims: Vec<&str> = text.lines().next().unwrap_or("").split(' ').collect();
    let (w, h) = (
        dims[0].parse::<u32>().expect("fixture width"),
        dims[1].parse::<u32>().expect("fixture height"),
    );
    let mut pixels = Vec::with_capacity((w * h) as usize);
    for _ in 0..h {
        let line = lines.next().expect("fixture row");
        for tok in line.split(' ') {
            let v = u32::from_str_radix(tok, 16).expect("fixture hex token");
            pixels.push([
                ((v >> 24) & 0xFF) as u8,
                ((v >> 16) & 0xFF) as u8,
                ((v >> 8) & 0xFF) as u8,
                (v & 0xFF) as u8,
            ]);
        }
    }
    assert_eq!(pixels.len(), (w * h) as usize, "fixture pixel count");
    RgbaImage::new(w, h, pixels).expect("fixture image is valid")
}

pub fn read_fixture(name: &str) -> RgbaImage {
    let text = std::fs::read_to_string(fixtures_dir().join(format!("{name}.txt")))
        .expect("fixture file readable");
    let mut lines = text.lines();
    lines.next();
    parse_rows(&text, lines)
}

pub fn read_golden(name: &str, angle: &str) -> (RgbaImage, f64, f64) {
    let text = std::fs::read_to_string(
        fixtures_dir()
            .join("golden")
            .join(format!("{name}-{angle}.txt")),
    )
    .expect("golden file readable");
    let mut lines = text.lines();
    lines.next();
    let offsets: Vec<&str> = lines
        .next()
        .expect("golden offsets line")
        .split(' ')
        .collect();
    let min_x = offsets[0].parse::<f64>().expect("golden minx");
    let min_y = offsets[1].parse::<f64>().expect("golden miny");
    (parse_rows(&text, lines), min_x, min_y)
}

/// The cluster map of an image: for each colour, the sorted
/// multiset of its 4-connected component sizes.
pub fn cluster_map(image: &RgbaImage) -> Vec<(Rgba, Vec<usize>)> {
    let (w, h) = (image.width() as usize, image.height() as usize);
    let mut seen = vec![false; w * h];
    let mut by_colour: std::collections::BTreeMap<Rgba, Vec<usize>> =
        std::collections::BTreeMap::new();
    for start in 0..w * h {
        if seen[start] {
            continue;
        }
        let colour = image.pixels()[start];
        let mut size = 0usize;
        let mut stack = vec![start];
        seen[start] = true;
        while let Some(idx) = stack.pop() {
            size += 1;
            let (x, y) = (idx % w, idx / w);
            for (nx, ny) in [
                (x.wrapping_sub(1), y),
                (x + 1, y),
                (x, y.wrapping_sub(1)),
                (x, y + 1),
            ] {
                if nx >= w || ny >= h {
                    continue;
                }
                let n_idx = ny * w + nx;
                if !seen[n_idx] && image.pixels()[n_idx] == colour {
                    seen[n_idx] = true;
                    stack.push(n_idx);
                }
            }
        }
        by_colour.entry(colour).or_default().push(size);
    }
    by_colour
        .into_iter()
        .map(|(colour, mut sizes)| {
            sizes.sort_unstable();
            (colour, sizes)
        })
        .collect()
}
