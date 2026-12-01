//! Graph evaluation: each op's reference semantics, executed in
//! topological order over memoised node outputs.
//!
//! Every op's arithmetic is defined in [`crate::graph::Op`]'s
//! docs; this module is the one implementation of those
//! definitions, and the crate's tests check each op against an
//! independently written reference computation of the same
//! definition.

use std::collections::BTreeMap;

use crate::graph::{BlendMode, Graph, MatteMode, Op};
use crate::{CompositeError, Frame, luma};

/// Evaluates the graph's output node over the named input layers.
///
/// # Errors
/// Returns `missing_layer` when an [`Op::Input`] names a layer
/// the caller did not supply, `size_mismatch` when two frames
/// meeting at one op differ in dimensions, and any structural
/// refusal [`Graph::validate`] would give (validation re-runs
/// here so a graph value is never trusted on construction
/// alone).
pub fn evaluate(graph: &Graph, inputs: &BTreeMap<String, Frame>) -> Result<Frame, CompositeError> {
    graph.validate()?;
    let order = graph.topological_order()?;
    let nodes: BTreeMap<&str, &crate::graph::Node> =
        graph.nodes().iter().map(|n| (n.id.as_str(), n)).collect();
    let mut slots: BTreeMap<&str, Vec<Option<String>>> = BTreeMap::new();
    for edge in graph.edges() {
        slots
            .entry(edge.to.as_str())
            .or_insert_with(|| vec![None; nodes[edge.to.as_str()].op.input_count()])[edge.input] =
            Some(edge.from.clone());
    }
    let mut outputs: BTreeMap<String, Frame> = BTreeMap::new();
    for id in &order {
        let node = nodes[id.as_str()];
        let mut args: Vec<&Frame> = Vec::with_capacity(node.op.input_count());
        if node.op.input_count() > 0 {
            for source in slots[id.as_str()].iter().flatten() {
                args.push(&outputs[source.as_str()]);
            }
        }
        let frame = apply(&node.op, &args, inputs, &node.id)?;
        outputs.insert(id.clone(), frame);
    }
    outputs
        .remove(graph.output())
        .ok_or_else(|| CompositeError::new("missing_output", "evaluation produced no output frame"))
}

fn apply(
    op: &Op,
    args: &[&Frame],
    inputs: &BTreeMap<String, Frame>,
    node_id: &str,
) -> Result<Frame, CompositeError> {
    match op {
        Op::Input { layer } => inputs.get(layer).cloned().ok_or_else(|| {
            CompositeError::new(
                "missing_layer",
                format!("node {node_id:?}: input layer {layer:?} was not supplied"),
            )
        }),
        Op::Blend { mode, opacity } => blend(args[0], args[1], *mode, *opacity),
        Op::Grade {
            exposure,
            gamma,
            saturation,
            offset,
        } => Ok(grade(args[0], *exposure, *gamma, *saturation, *offset)),
        Op::Blur { radius } => Ok(box_blur(args[0], *radius)),
        Op::Glow {
            threshold,
            strength,
            radius,
        } => Ok(glow(args[0], *threshold, *strength, *radius)),
        Op::Bokeh {
            focus_depth,
            coefficient,
            max_radius,
        } => bokeh(args[0], args[1], *focus_depth, *coefficient, *max_radius),
        Op::Warp { strength } => warp(args[0], args[1], *strength),
        Op::Matte {
            mode,
            target,
            tolerance,
            softness,
        } => Ok(matte(args[0], *mode, *target, *tolerance, *softness)),
        Op::KeyMix => key_mix(args[0], args[1], args[2]),
        Op::Grain { seed, amount } => Ok(grain(args[0], *seed, *amount)),
    }
}

fn check_same_size(a: &Frame, b: &Frame, what: &str) -> Result<(), CompositeError> {
    if a.width() != b.width() || a.height() != b.height() {
        return Err(CompositeError::new(
            "size_mismatch",
            format!(
                "{what}: frame sizes {}x{} and {}x{} differ",
                a.width(),
                a.height(),
                b.width(),
                b.height()
            ),
        ));
    }
    Ok(())
}

fn blend(
    base: &Frame,
    layer: &Frame,
    mode: BlendMode,
    opacity: f32,
) -> Result<Frame, CompositeError> {
    check_same_size(base, layer, "blend")?;
    let opacity = opacity.clamp(0.0, 1.0);
    let mut out = Vec::with_capacity(base.pixels().len());
    for (b, l) in base.pixels().iter().zip(layer.pixels()) {
        let a = l[3] * opacity;
        let mut px = [0.0f32; 4];
        for c in 0..3 {
            let blended = match mode {
                BlendMode::Over => l[c],
                BlendMode::Multiply => b[c] * l[c],
                BlendMode::Screen => 1.0 - (1.0 - b[c]) * (1.0 - l[c]),
                BlendMode::Add => b[c] + l[c],
            };
            px[c] = b[c] * (1.0 - a) + blended * a;
        }
        px[3] = a + b[3] * (1.0 - a);
        out.push(px);
    }
    Frame::new(base.width(), base.height(), out)
}

fn grade(frame: &Frame, exposure: f32, gamma: f32, saturation: f32, offset: f32) -> Frame {
    let mut out = Vec::with_capacity(frame.pixels().len());
    for px in frame.pixels() {
        let mut rgb = [
            px[0] * exposure + offset,
            px[1] * exposure + offset,
            px[2] * exposure + offset,
        ];
        let grey = luma(rgb);
        for c in &mut rgb {
            *c = grey + (*c - grey) * saturation;
            *c = c.max(0.0).powf(gamma);
        }
        out.push([rgb[0], rgb[1], rgb[2], px[3]]);
    }
    Frame::new(frame.width(), frame.height(), out).expect("grade preserves frame dimensions")
}

/// The one box-blur implementation; [`Op::Glow`] reuses it so
/// "blurred" means the same thing everywhere in the crate.
pub fn box_blur(frame: &Frame, radius: u32) -> Frame {
    if radius == 0 {
        return frame.clone();
    }
    let (w, h) = (frame.width() as usize, frame.height() as usize);
    let r = radius as usize;
    let kernel = (2 * r + 1) as f32;
    let mut horizontal = vec![[0.0f32; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for k in 0..=(2 * r) {
                let sx = (x + k).saturating_sub(r).min(w - 1);
                let px = frame.pixel(sx as u32, y as u32);
                for c in 0..4 {
                    acc[c] += px[c];
                }
            }
            for c in 0..4 {
                horizontal[y * w + x][c] = acc[c] / kernel;
            }
        }
    }
    let mut out = vec![[0.0f32; 4]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut acc = [0.0f32; 4];
            for k in 0..=(2 * r) {
                let sy = (y + k).saturating_sub(r).min(h - 1);
                let px = horizontal[sy * w + x];
                for c in 0..4 {
                    acc[c] += px[c];
                }
            }
            for c in 0..4 {
                out[y * w + x][c] = acc[c] / kernel;
            }
        }
    }
    Frame::new(frame.width(), frame.height(), out).expect("blur preserves frame dimensions")
}

fn glow(frame: &Frame, threshold: f32, strength: f32, radius: u32) -> Frame {
    let bright_pixels: Vec<[f32; 4]> = frame
        .pixels()
        .iter()
        .map(|px| {
            [
                (px[0] - threshold).max(0.0),
                (px[1] - threshold).max(0.0),
                (px[2] - threshold).max(0.0),
                px[3],
            ]
        })
        .collect();
    let bright = Frame::new(frame.width(), frame.height(), bright_pixels)
        .expect("bright-pass preserves frame dimensions");
    let blurred = box_blur(&bright, radius);
    let mut out = Vec::with_capacity(frame.pixels().len());
    for (px, b) in frame.pixels().iter().zip(blurred.pixels()) {
        out.push([
            px[0] + b[0] * strength,
            px[1] + b[1] * strength,
            px[2] + b[2] * strength,
            px[3],
        ]);
    }
    Frame::new(frame.width(), frame.height(), out).expect("glow preserves frame dimensions")
}

fn bokeh(
    image: &Frame,
    depth: &Frame,
    focus_depth: f32,
    coefficient: f32,
    max_radius: f32,
) -> Result<Frame, CompositeError> {
    check_same_size(image, depth, "bokeh")?;
    // Ring taps: centre plus 8 directions, in a fixed order.
    const TAPS: [(f32, f32); 9] = [
        (0.0, 0.0),
        (1.0, 0.0),
        (1.0, 1.0),
        (0.0, 1.0),
        (-1.0, 1.0),
        (-1.0, 0.0),
        (-1.0, -1.0),
        (0.0, -1.0),
        (1.0, -1.0),
    ];
    let (w, h) = (image.width(), image.height());
    let mut out = Vec::with_capacity(image.pixels().len());
    for y in 0..h {
        for x in 0..w {
            let d = depth.pixel(x, y)[0];
            let radius = (coefficient * (d - focus_depth).abs()).min(max_radius.max(0.0));
            let mut acc = [0.0f32; 4];
            for (dx, dy) in TAPS {
                let tap = image.sample_bilinear(x as f32 + dx * radius, y as f32 + dy * radius);
                for c in 0..4 {
                    acc[c] += tap[c];
                }
            }
            let mut px = [0.0f32; 4];
            for c in 0..3 {
                px[c] = acc[c] / 9.0;
            }
            px[3] = image.pixel(x, y)[3];
            out.push(px);
        }
    }
    Frame::new(w, h, out)
}

fn warp(image: &Frame, offset: &Frame, strength: f32) -> Result<Frame, CompositeError> {
    check_same_size(image, offset, "warp")?;
    let (w, h) = (image.width(), image.height());
    let mut out = Vec::with_capacity(image.pixels().len());
    for y in 0..h {
        for x in 0..w {
            let o = offset.pixel(x, y);
            let sx = x as f32 + (o[0] - 0.5) * strength;
            let sy = y as f32 + (o[1] - 0.5) * strength;
            out.push(image.sample_bilinear(sx, sy));
        }
    }
    Frame::new(w, h, out)
}

fn matte(frame: &Frame, mode: MatteMode, target: [f32; 3], tolerance: f32, softness: f32) -> Frame {
    let target_luma = luma(target);
    let mut out = Vec::with_capacity(frame.pixels().len());
    for px in frame.pixels() {
        let distance = match mode {
            MatteMode::Luma => (luma([px[0], px[1], px[2]]) - target_luma).abs(),
            MatteMode::Chroma => {
                let dr = px[0] - target[0];
                let dg = px[1] - target[1];
                let db = px[2] - target[2];
                (dr * dr + dg * dg + db * db).sqrt()
            }
        };
        let alpha = if softness > 0.0 {
            ((distance - tolerance) / softness).clamp(0.0, 1.0)
        } else if distance > tolerance {
            1.0
        } else {
            0.0
        };
        out.push([px[0], px[1], px[2], alpha]);
    }
    Frame::new(frame.width(), frame.height(), out).expect("matte preserves frame dimensions")
}

fn key_mix(fg: &Frame, bg: &Frame, matte: &Frame) -> Result<Frame, CompositeError> {
    check_same_size(fg, bg, "key_mix")?;
    check_same_size(fg, matte, "key_mix")?;
    let mut out = Vec::with_capacity(fg.pixels().len());
    for ((f, b), m) in fg.pixels().iter().zip(bg.pixels()).zip(matte.pixels()) {
        let mix = m[3];
        let mut px = [0.0f32; 4];
        for c in 0..4 {
            px[c] = f[c] * mix + b[c] * (1.0 - mix);
        }
        out.push(px);
    }
    Frame::new(fg.width(), fg.height(), out)
}

fn grain(frame: &Frame, seed: u64, amount: f32) -> Frame {
    let (w, h) = (frame.width(), frame.height());
    let mut out = Vec::with_capacity(frame.pixels().len());
    for y in 0..h {
        for x in 0..w {
            let px = frame.pixel(x, y);
            let noise = hash_noise(seed, x, y);
            out.push([
                px[0] + noise * amount,
                px[1] + noise * amount,
                px[2] + noise * amount,
                px[3],
            ]);
        }
    }
    Frame::new(w, h, out).expect("grain preserves frame dimensions")
}

/// SplitMix64 finalizer over `(seed, x, y)`, mapped to
/// `[-0.5, 0.5)`. Integer arithmetic only — identical on every
/// platform by construction.
fn hash_noise(seed: u64, x: u32, y: u32) -> f32 {
    let mut z = seed
        .wrapping_add(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((x as u64) << 32)
        .wrapping_add(y as u64);
    z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    z = z ^ (z >> 31);
    let unit = (z >> 40) as f32 / (1u64 << 24) as f32;
    unit - 0.5
}
