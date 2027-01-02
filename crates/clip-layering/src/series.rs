//! `series` — clip series construction, a definition-for-definition
//! mirror of the measurement code path of record (the fluidity
//! instrument's `measure_principal.clip_series` over `fluidity.py`):
//! the layering surface must see exactly the series the instrument
//! measures, or the layered artefact and its measurement diverge.
//!
//! - fs = meta `sample_rate`, or 60.0 when falsy (0 / missing);
//! - t_end = the maximum key time over all channels;
//! - the grid is `arange(0, t_end + 1e-9, 1/fs)` in numpy's
//!   construction (length = ceil((stop - start) / step), values
//!   start + i * step);
//! - scalar channels are cubic-Hermite evaluations of their key
//!   arrays (`eval_scalar`; |out-slope| >= 1e17 reads stepped);
//! - quaternion channels are nlerp-sampled with sign alignment
//!   (`sample_quat`) into four component series named
//!   `<channel name>` + `x`/`y`/`z`/`w`.

use serde_json::Value;

use crate::npz::{ClipStore, NpyArray};
use crate::{LayerError, LayerResult};

/// The stepped-slope sentinel of the format (`fluidity.INF_SLOPE`).
pub const INF_SLOPE: f64 = 1e17;

/// One channel of the `_meta` channel table.
#[derive(Debug, Clone, PartialEq)]
pub struct ChannelMeta {
    pub key: String,
    pub name: String,
    pub kind: String,
    pub n_keys: usize,
}

/// The parsed `_meta` document: the fields the format defines,
/// plus the whole document for provenance-preserving rewrite.
#[derive(Debug, Clone)]
pub struct ClipMeta {
    pub name: String,
    pub sample_rate: f64,
    pub channels: Vec<ChannelMeta>,
    pub document: Value,
}

/// One sampled series on the clip grid.
#[derive(Debug, Clone)]
pub struct Series {
    /// Series name (channel name, or channel name + component
    /// letter for quaternion components).
    pub name: String,
    /// Index into `ClipMeta::channels` this series comes from.
    pub channel: usize,
    /// True when this series is a quaternion component (never
    /// layered; see the design's channel-mapping rule).
    pub quat_component: bool,
    pub values: Vec<f64>,
}

fn err(message: impl Into<String>) -> LayerError {
    LayerError::new("TG-LAYER-META", message)
}

/// Parse the `_meta` member of a store.
pub fn parse_meta(store: &ClipStore) -> LayerResult<ClipMeta> {
    let member = store
        .get("_meta.npy")
        .ok_or_else(|| err("store has no _meta member"))?;
    let bytes = match &member.array {
        NpyArray::U8 { data } => data,
        _ => return Err(err("_meta member is not a uint8 array")),
    };
    let text = std::str::from_utf8(bytes).map_err(|_| err("_meta is not UTF-8"))?;
    let document: Value =
        serde_json::from_str(text).map_err(|e| err(format!("_meta does not parse: {e}")))?;
    let name = document
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("")
        .to_string();
    let sample_rate = document
        .get("sample_rate")
        .and_then(Value::as_f64)
        .unwrap_or(0.0);
    let chan_values = document
        .get("channels")
        .and_then(Value::as_array)
        .ok_or_else(|| err("_meta has no channels array"))?;
    let mut channels = Vec::with_capacity(chan_values.len());
    for cv in chan_values {
        channels.push(ChannelMeta {
            key: cv
                .get("key")
                .and_then(Value::as_str)
                .ok_or_else(|| err("channel entry lacks a key"))?
                .to_string(),
            name: cv
                .get("name")
                .and_then(Value::as_str)
                .ok_or_else(|| err("channel entry lacks a name"))?
                .to_string(),
            kind: cv
                .get("kind")
                .and_then(Value::as_str)
                .ok_or_else(|| err("channel entry lacks a kind"))?
                .to_string(),
            n_keys: cv
                .get("n_keys")
                .and_then(Value::as_u64)
                .ok_or_else(|| err("channel entry lacks n_keys"))? as usize,
        });
    }
    Ok(ClipMeta {
        name,
        sample_rate,
        channels,
        document,
    })
}

/// Key rows of one channel as a row-major matrix (t, v, ...) —
/// the channel's f64 array reshaped by its declared column count.
pub fn channel_keys(
    store: &ClipStore,
    meta: &ClipMeta,
    channel: usize,
) -> LayerResult<Vec<Vec<f64>>> {
    let cm = &meta.channels[channel];
    let member = store
        .get(&format!("{}.npy", cm.key))
        .ok_or_else(|| err(format!("store lacks member for channel key {:?}", cm.key)))?;
    match &member.array {
        NpyArray::F64 { shape, data } => {
            let (rows, cols) = *shape;
            let mut out = Vec::with_capacity(rows);
            for r in 0..rows {
                out.push(data[r * cols..(r + 1) * cols].to_vec());
            }
            Ok(out)
        }
        _ => Err(err(format!("channel {:?} is not an f64 array", cm.name))),
    }
}

/// The clip's sample rate under the instrument's rule.
pub fn clip_fs(meta: &ClipMeta) -> f64 {
    if meta.sample_rate == 0.0 {
        60.0
    } else {
        meta.sample_rate
    }
}

/// The numpy-arange grid: `arange(0, t_end + 1e-9, 1/fs)`.
pub fn grid(fs: f64, t_end: f64) -> Vec<f64> {
    let step = 1.0 / fs;
    let stop = t_end + 1e-9;
    let n = (stop / step).ceil() as usize;
    (0..n).map(|i| i as f64 * step).collect()
}

/// Count of keys with time <= t (numpy `searchsorted(..., 'right')`).
fn searchsorted_right(times: &[f64], t: f64) -> usize {
    times.partition_point(|&x| x <= t)
}

/// Cubic-Hermite evaluation of a scalar key array
/// (`fluidity.eval_scalar`, mirrored operation for operation).
pub fn eval_scalar(keys: &[[f64; 4]], tgrid: &[f64]) -> Vec<f64> {
    if keys.is_empty() {
        return vec![0.0; tgrid.len()];
    }
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by(|&a, &b| {
        keys[a][0]
            .partial_cmp(&keys[b][0])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let sorted: Vec<[f64; 4]> = order.iter().map(|&i| keys[i]).collect();
    let times: Vec<f64> = sorted.iter().map(|k| k[0]).collect();
    let mut out = Vec::with_capacity(tgrid.len());
    for &tg in tgrid {
        let i = searchsorted_right(&times, tg) as i64 - 1;
        if i < 0 {
            out.push(sorted[0][1]);
            continue;
        }
        let i = i as usize;
        if i >= sorted.len() - 1 {
            out.push(sorted[sorted.len() - 1][1]);
            continue;
        }
        let (t0, v0, m0) = (sorted[i][0], sorted[i][1], sorted[i][3]);
        let (t1, v1, m1) = (sorted[i + 1][0], sorted[i + 1][1], sorted[i + 1][2]);
        let dt = t1 - t0;
        if dt <= 0.0 || m0.abs() >= INF_SLOPE {
            out.push(v0);
            continue;
        }
        let u = (tg - t0) / dt;
        let (u2, u3) = (u * u, u * u * u);
        let h00 = 2.0 * u3 - 3.0 * u2 + 1.0;
        let h10 = u3 - 2.0 * u2 + u;
        let h01 = -2.0 * u3 + 3.0 * u2;
        let h11 = u3 - u2;
        out.push(h00 * v0 + h10 * dt * m0 + h01 * v1 + h11 * dt * m1);
    }
    out
}

/// Nlerp sampling of a quaternion key array
/// (`fluidity.sample_quat`, mirrored operation for operation).
pub fn sample_quat(keys: &[[f64; 5]], tgrid: &[f64]) -> Vec<[f64; 4]> {
    if keys.is_empty() {
        return vec![[0.0, 0.0, 0.0, 1.0]; tgrid.len()];
    }
    let mut order: Vec<usize> = (0..keys.len()).collect();
    order.sort_by(|&a, &b| {
        keys[a][0]
            .partial_cmp(&keys[b][0])
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    let sorted: Vec<[f64; 5]> = order.iter().map(|&i| keys[i]).collect();
    let times: Vec<f64> = sorted.iter().map(|k| k[0]).collect();
    let mut out = Vec::with_capacity(tgrid.len());
    for &tg in tgrid {
        let i = searchsorted_right(&times, tg) as i64 - 1;
        if i < 0 {
            out.push([sorted[0][1], sorted[0][2], sorted[0][3], sorted[0][4]]);
            continue;
        }
        let i = i as usize;
        if i >= sorted.len() - 1 {
            let k = sorted[sorted.len() - 1];
            out.push([k[1], k[2], k[3], k[4]]);
            continue;
        }
        let a = sorted[i];
        let mut b = sorted[i + 1];
        let u = if sorted[i + 1][0] > sorted[i][0] {
            (tg - sorted[i][0]) / (sorted[i + 1][0] - sorted[i][0])
        } else {
            0.0
        };
        let dot = a[1] * b[1] + a[2] * b[2] + a[3] * b[3] + a[4] * b[4];
        if dot < 0.0 {
            b = [b[0], -b[1], -b[2], -b[3], -b[4]];
        }
        let mut q = [0.0f64; 4];
        for c in 0..4 {
            q[c] = (1.0 - u) * a[1 + c] + u * b[1 + c];
        }
        let nrm = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
        if nrm > 0.0 {
            for v in &mut q {
                *v /= nrm;
            }
        } else {
            q = [a[1], a[2], a[3], a[4]];
        }
        out.push(q);
    }
    out
}

/// Build every series of a clip, in `_meta` channel order
/// (quaternion channels expand to four component series in
/// x, y, z, w order). Returns (fs, t_end, grid, series).
pub fn build_series(
    store: &ClipStore,
    meta: &ClipMeta,
) -> LayerResult<(f64, f64, Vec<f64>, Vec<Series>)> {
    let fs = clip_fs(meta);
    let mut t_end = 0.0f64;
    let mut key_rows: Vec<Vec<Vec<f64>>> = Vec::with_capacity(meta.channels.len());
    for ci in 0..meta.channels.len() {
        let rows = channel_keys(store, meta, ci)?;
        for row in &rows {
            if !row.is_empty() {
                t_end = t_end.max(row[0]);
            }
        }
        key_rows.push(rows);
    }
    let tg = grid(fs, t_end);
    let mut series = Vec::new();
    for (ci, cm) in meta.channels.iter().enumerate() {
        let rows = &key_rows[ci];
        if cm.kind == "quat" {
            let keys: Vec<[f64; 5]> = rows
                .iter()
                .map(|r| {
                    if r.len() != 5 {
                        Err(err(format!(
                            "quat channel {:?} has {} columns, expected 5",
                            cm.name,
                            r.len()
                        )))
                    } else {
                        Ok([r[0], r[1], r[2], r[3], r[4]])
                    }
                })
                .collect::<LayerResult<Vec<_>>>()?;
            let sampled = sample_quat(&keys, &tg);
            for (comp, letter) in "xyzw".chars().enumerate() {
                series.push(Series {
                    name: format!("{}{}", cm.name, letter),
                    channel: ci,
                    quat_component: true,
                    values: sampled.iter().map(|q| q[comp]).collect(),
                });
            }
        } else {
            let keys: Vec<[f64; 4]> = rows
                .iter()
                .map(|r| {
                    if r.len() != 4 {
                        Err(err(format!(
                            "scalar channel {:?} has {} columns, expected 4",
                            cm.name,
                            r.len()
                        )))
                    } else {
                        Ok([r[0], r[1], r[2], r[3]])
                    }
                })
                .collect::<LayerResult<Vec<_>>>()?;
            series.push(Series {
                name: cm.name.clone(),
                channel: ci,
                quat_component: false,
                values: eval_scalar(&keys, &tg),
            });
        }
    }
    Ok((fs, t_end, tg, series))
}

/// Peak-to-peak range of a series (numpy `ptp`; 0 on empty).
pub fn ptp(x: &[f64]) -> f64 {
    let mut lo = f64::INFINITY;
    let mut hi = f64::NEG_INFINITY;
    for &v in x {
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if lo.is_finite() { hi - lo } else { 0.0 }
}

/// A percentile with numpy's default linear interpolation
/// (rank = p/100 * (n - 1) over the sorted values).
pub fn percentile(values: &[f64], p: f64) -> f64 {
    let mut v = values.to_vec();
    v.sort_by(|a, b| a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal));
    if v.len() == 1 {
        return v[0];
    }
    let rank = p / 100.0 * (v.len() - 1) as f64;
    let lo = rank.floor() as usize;
    let hi = (lo + 1).min(v.len() - 1);
    let frac = rank - lo as f64;
    v[lo] + (v[hi] - v[lo]) * frac
}
