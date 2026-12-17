//! `layer` — the layering engine.
//!
//! Per the design of record: each principal scalar channel of a
//! census clip drives its own 8-node hanging chain (the R3 corpus
//! gate's chain, verbatim geometry) through the landed `chain3d`
//! solver; the tip node's solved absolute angle re-performs the
//! channel's motion and is written back onto the channel as dense
//! keys on the clip's own grid. Quaternion channels and
//! non-principal channels are re-emitted as their raw payload
//! bytes. A clip with no layerable channel passes through as its
//! original bytes.

use motion_scene_core::secondary::{
    Chain, ChainNode, InitialState, LoopMode, SecondaryFragment, SolverProfileRef,
};
use motion_scene_core::secondary_chain3d::evaluate_chain3d_chain;
use serde_json::Value;
use sha2::{Digest, Sha256};

use crate::npz::{read_store, write_npy_f64, write_npy_u8, write_store};
use crate::params::Params;
use crate::series::{build_series, parse_meta, percentile, ptp};
use crate::{LayerError, LayerResult};

/// The surface's provenance stamp, written into layered `_meta`.
pub const SURFACE_ID: &str = "clip-layering/1";

/// What one clip's layering produced.
#[derive(Debug)]
pub struct LayerOutcome {
    /// The output store's bytes (the input bytes verbatim when
    /// nothing was layered).
    pub bytes: Vec<u8>,
    /// Names of the channels that were layered, in meta order.
    pub layered_channels: Vec<String>,
    /// True when no channel was layerable and `bytes` is the
    /// input artefact itself.
    pub passthrough: bool,
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

/// The gate chain of record, parameterised by the params file's
/// geometry: node i at rest [0, -i/(N-1), 0], depth i/(N-1).
fn layer_chain(params: &Params, driver_name: &str) -> Chain {
    let n = params.nodes;
    let nodes: Vec<ChainNode> = (0..n)
        .map(|i| ChainNode {
            name: format!("n{i}"),
            depth: i as f64 / (n - 1) as f64,
            rest: [0.0, -(i as f64) / (n - 1) as f64, 0.0],
            radius: params.node_radius,
        })
        .collect();
    Chain {
        name: "layer-chain".into(),
        driver: driver_name.into(),
        blend_weight: 1.0,
        nodes,
        authored: None,
        solver: Some(params.solver.clone()),
        colliders: Vec::new(),
        surface_thickness: params.surface_thickness,
        overshoot: None,
        initial_state: InitialState::Rest,
        loop_mode: LoopMode::Reset,
    }
}

fn layer_fragment(params: &Params, chain: Chain, fs: f64) -> SecondaryFragment {
    SecondaryFragment {
        solver_profile: SolverProfileRef {
            id: "chain3d".into(),
            version: 1,
        },
        frame_rate_hz: fs,
        substeps: params.substeps,
        constraint_iterations: params.constraint_iterations,
        conversion: None,
        chains: vec![chain],
        anticipation: Vec::new(),
    }
}

/// Solve one channel's series through the chain and return the
/// re-performed series (the write-back values on the same grid).
fn solve_channel(x: &[f64], fs: f64, params: &Params, channel_name: &str) -> LayerResult<Vec<f64>> {
    let range = ptp(x);
    if range <= 0.0 {
        return Err(LayerError::new(
            "TG-LAYER-RANGE",
            format!("channel {channel_name:?} has zero range and cannot drive a chain"),
        ));
    }
    let theta: Vec<f64> = x.iter().map(|v| (v - x[0]) * (0.5 / range)).collect();
    let chain = layer_chain(params, channel_name);
    let frag = layer_fragment(params, chain.clone(), fs);
    // Pose stream: node rests rotated about Z by theta, the
    // gate fixture's formula.
    let animated: Vec<Vec<[f64; 3]>> = theta
        .iter()
        .map(|t| {
            let (c, s) = (t.cos(), t.sin());
            chain
                .nodes
                .iter()
                .map(|n| {
                    [
                        n.rest[0] * c - n.rest[1] * s,
                        n.rest[0] * s + n.rest[1] * c,
                        n.rest[2],
                    ]
                })
                .collect()
        })
        .collect();
    let out = evaluate_chain3d_chain(&frag, &chain, &animated).map_err(|e| {
        LayerError::new(
            "TG-LAYER-SOLVER",
            format!(
                "chain3d refused channel {channel_name:?}: {} ({})",
                e.message, e.code
            ),
        )
    })?;
    if out.len() != x.len() {
        return Err(LayerError::new(
            "TG-LAYER-SOLVER",
            format!(
                "chain3d returned {} frames for a {}-frame stream",
                out.len(),
                x.len()
            ),
        ));
    }
    let tip = params.nodes - 1;
    let phi: Vec<f64> = out
        .iter()
        .map(|frame| {
            let p = frame[tip];
            let root = frame[0];
            (p[0] - root[0]).atan2(-(p[1] - root[1]))
        })
        .collect();
    let scale_back = range / 0.5;
    Ok(x.iter()
        .zip(phi.iter())
        .map(|(_, ph)| x[0] + (ph - phi[0]) * scale_back)
        .collect())
}

/// Dense key array for a layered channel: one key per grid
/// point, value = the re-performed series, slopes = its grid
/// derivative (central differences, one-sided at the ends).
/// Hermite evaluation at a key time returns the key value
/// exactly, so the instrument reads the layered series verbatim
/// at its own grid points.
fn dense_keys(tg: &[f64], values: &[f64]) -> Vec<f64> {
    let n = values.len();
    let mut out = Vec::with_capacity(n * 4);
    for i in 0..n {
        let slope = if n < 2 {
            0.0
        } else if i == 0 {
            (values[1] - values[0]) / (tg[1] - tg[0])
        } else if i == n - 1 {
            (values[n - 1] - values[n - 2]) / (tg[n - 1] - tg[n - 2])
        } else {
            (values[i + 1] - values[i - 1]) / (tg[i + 1] - tg[i - 1])
        };
        out.extend_from_slice(&[tg[i], values[i], slope, slope]);
    }
    out
}

/// Layer one clip store. `input` is the store's exact bytes;
/// `source_sha256` is their hash (carried into provenance).
pub fn layer_clip(input: &[u8], params: &Params, source_sha256: &str) -> LayerResult<LayerOutcome> {
    let store = read_store(input)?;
    let meta = parse_meta(&store)?;
    let (fs, _t_end, tg, series) = build_series(&store, &meta)?;
    if series.is_empty() {
        return Err(LayerError::new(
            "TG-LAYER-EMPTY",
            "clip has no channels to layer",
        ));
    }
    let ranges: Vec<f64> = series.iter().map(|s| ptp(&s.values)).collect();
    let scale = percentile(&ranges, 95.0);
    if scale <= 0.0 {
        return Ok(LayerOutcome {
            bytes: input.to_vec(),
            layered_channels: Vec::new(),
            passthrough: true,
        });
    }
    // Principal flags per series, mirroring measure_segmented:
    // ptp >= 25% of the clip's p95 channel scale.
    let principal: Vec<bool> = ranges.iter().map(|r| *r >= 0.25 * scale).collect();

    // Decide the layered channel set: scalar-kind channels whose
    // own series is principal. Quaternion channels never layer.
    let mut layered_series: Vec<(usize, Vec<f64>)> = Vec::new(); // (channel idx, new values)
    let mut layered_names: Vec<String> = Vec::new();
    for (ci, cm) in meta.channels.iter().enumerate() {
        if cm.kind == "quat" {
            continue;
        }
        let sidx = series
            .iter()
            .position(|s| s.channel == ci && !s.quat_component)
            .ok_or_else(|| {
                LayerError::new(
                    "TG-LAYER-META",
                    format!("scalar channel {:?} produced no series", cm.name),
                )
            })?;
        if !principal[sidx] {
            continue;
        }
        let solved = solve_channel(&series[sidx].values, fs, params, &cm.name)?;
        layered_series.push((ci, solved));
        layered_names.push(cm.name.clone());
    }
    if layered_series.is_empty() {
        return Ok(LayerOutcome {
            bytes: input.to_vec(),
            layered_channels: Vec::new(),
            passthrough: true,
        });
    }

    // Rebuild the store in the source's member order: layered
    // channels get dense-key payloads, every other member is
    // re-emitted from its raw payload bytes, and _meta is
    // rewritten with updated key counts + the provenance block.
    let mut new_meta = meta.document.clone();
    {
        let channels = new_meta
            .get_mut("channels")
            .and_then(Value::as_array_mut)
            .ok_or_else(|| {
                LayerError::new("TG-LAYER-META", "_meta channels vanished during rewrite")
            })?;
        for (ci, _) in &layered_series {
            channels[*ci]["n_keys"] = Value::from(tg.len());
        }
        new_meta["layering"] = serde_json::json!({
            "surface": SURFACE_ID,
            "params_sha256": params.sha256,
            "source_sha256": source_sha256,
            "fs": fs,
            "layered_channels": layered_names,
        });
    }
    let meta_payload = write_npy_u8(new_meta.to_string().as_bytes());
    let mut members: Vec<(String, Vec<u8>)> = Vec::with_capacity(store.members.len());
    for member in &store.members {
        if member.name == "_meta.npy" {
            members.push((member.name.clone(), meta_payload.clone()));
            continue;
        }
        let chan_idx = meta
            .channels
            .iter()
            .position(|cm| format!("{}.npy", cm.key) == member.name);
        if let Some(ci) = chan_idx
            && let Some((_, values)) = layered_series.iter().find(|(c, _)| *c == ci)
        {
            let keys = dense_keys(&tg, values);
            members.push((member.name.clone(), write_npy_f64((tg.len(), 4), &keys)));
            continue;
        }
        members.push((member.name.clone(), member.raw_npy.clone()));
    }
    Ok(LayerOutcome {
        bytes: write_store(&members),
        layered_channels: layered_names,
        passthrough: false,
    })
}
