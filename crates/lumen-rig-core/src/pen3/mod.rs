//! pen3: bundled copy of the posed-envelope/3 runtime
//! evaluator, landed in lumen-rig-core under the
//! lumen/torogao independence ruling (shared mechanism, own
//! copy, no runtime dependency between the engines).
//!
//! Origin: the posed-envelope3 crate in NTRanch/torogao
//! (crates/posed-envelope3), copied 2026-12-03 by the
//! posed-envelope/3 programme tranche T3. The code below the
//! header is byte-identical to the torogao original; parity
//! with the original is proven by the seat parity battery
//! (byte-identical sweep output and replay hashes on the
//! witness artefact) recorded in the programme's T3-RECORD,
//! and guarded in-tree by tests/pen3_evaluator.rs against the
//! synthetic fixture the two copies share.
//!
//! A /3 artefact is a frozen function from pose features
//! (rest-relative rotation vectors of a declared joint chain)
//! to a bind-space delta field over a declared garment
//! region: an SVD basis of delta fields blended by a tiny
//! bias-free MLP. Evaluation is pure f64, single-threaded,
//! and byte-deterministic. The basis payload is SHA-256
//! verified on load; range violations refuse by name
//! (PEN3-RANGE) -- the evaluator never extrapolates. The
//! format is specified in SPEC.md beside this module.
//!
//! Rest-vanishing is structural: the feature expansion
//! vanishes at 0 componentwise and the network carries no
//! bias terms, so weights at the rest pose are exactly zero
//! and the evaluated field is exactly zero.
//!
//! Bloch note: the mechanism crosses; no character data does.
//! This module ships only the synthetic fixture; the witness
//! artefact it was proven against stays on the torogao side.

pub mod sha256;

use std::fs;
use std::path::{Path, PathBuf};

/// Refusal codes, printed as `CODE: message` (SPEC.md).
#[derive(Debug, Clone, PartialEq)]
pub enum Pen3Error {
    /// PEN3-HASH: a payload hash does not match its pin.
    Hash(String),
    /// PEN3-RANGE: pose input outside its fitted range.
    Range(String),
    /// PEN3-FORMAT: payload or manifest malformed.
    Format(String),
    /// PEN3-PIN: garment / base-field pin mismatch.
    Pin(String),
    /// PEN3-IO: output write failure.
    Io(String),
}

impl Pen3Error {
    pub fn code(&self) -> &'static str {
        match self {
            Pen3Error::Hash(_) => "PEN3-HASH",
            Pen3Error::Range(_) => "PEN3-RANGE",
            Pen3Error::Format(_) => "PEN3-FORMAT",
            Pen3Error::Pin(_) => "PEN3-PIN",
            Pen3Error::Io(_) => "PEN3-IO",
        }
    }
    pub fn message(&self) -> &str {
        match self {
            Pen3Error::Hash(m)
            | Pen3Error::Range(m)
            | Pen3Error::Format(m)
            | Pen3Error::Pin(m)
            | Pen3Error::Io(m) => m,
        }
    }
}

impl std::fmt::Display for Pen3Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code(), self.message())
    }
}

impl std::error::Error for Pen3Error {}

fn fmt_err(msg: impl Into<String>) -> Pen3Error {
    Pen3Error::Format(msg.into())
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}

impl<'a> Reader<'a> {
    fn u32(&mut self) -> Result<u32, Pen3Error> {
        if self.pos + 4 > self.buf.len() {
            return Err(fmt_err("model.bin truncated (u32)"));
        }
        let v = u32::from_le_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        Ok(v)
    }
    fn f64(&mut self) -> Result<f64, Pen3Error> {
        if self.pos + 8 > self.buf.len() {
            return Err(fmt_err("model.bin truncated (f64)"));
        }
        let v = f64::from_le_bytes(self.buf[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        Ok(v)
    }
    fn f64s(&mut self, n: usize) -> Result<Vec<f64>, Pen3Error> {
        (0..n).map(|_| self.f64()).collect()
    }
    fn bytes(&mut self, n: usize) -> Result<&'a [u8], Pen3Error> {
        if self.pos + n > self.buf.len() {
            return Err(fmt_err("model.bin truncated (bytes)"));
        }
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(s)
    }
}

/// A loaded, hash-verified posed-envelope/3 artefact.
pub struct Pen3Artefact {
    /// Region vertex count R.
    pub region_verts: usize,
    /// Basis count k.
    pub k: usize,
    /// MLP hidden size.
    pub hidden: usize,
    /// Number of pose inputs (9).
    pub n_inputs: usize,
    /// Feature dimension (27).
    pub feature_dim: usize,
    in_lo: Vec<f64>,
    in_hi: Vec<f64>,
    in_scale: Vec<f64>,
    w1: Vec<f64>,
    w2: Vec<f64>,
    basis: Vec<f64>,
    /// sha256 of basis.f64le, as pinned in model.bin.
    pub basis_sha256: [u8; 32],
}

fn read_file(dir: &Path, name: &str) -> Result<Vec<u8>, Pen3Error> {
    let p: PathBuf = dir.join(name);
    fs::read(&p).map_err(|e| fmt_err(format!("cannot read {}: {e}", p.display())))
}

impl Pen3Artefact {
    /// Load an artefact directory, verifying the basis payload
    /// against the pin embedded in model.bin (PEN3-HASH) and
    /// the payload layout against its declared sizes
    /// (PEN3-FORMAT).
    pub fn load(dir: &Path) -> Result<Pen3Artefact, Pen3Error> {
        let mbuf = read_file(dir, "model.bin")?;
        if mbuf.len() < 4 || &mbuf[0..4] != b"PEN3" {
            return Err(fmt_err("model.bin magic mismatch (expected PEN3)"));
        }
        let mut rd = Reader { buf: &mbuf, pos: 4 };
        let version = rd.u32()?;
        if version != 1 {
            return Err(fmt_err(format!("unsupported model.bin version {version}")));
        }
        let r = rd.u32()? as usize;
        let k = rd.u32()? as usize;
        let hidden = rd.u32()? as usize;
        let n_inputs = rd.u32()? as usize;
        let feature_dim = rd.u32()? as usize;
        if n_inputs != 9 || feature_dim != 3 * n_inputs {
            return Err(fmt_err(format!(
                "feature-dimension mismatch: n_inputs {n_inputs}, feature_dim {feature_dim}"
            )));
        }
        let in_lo = rd.f64s(n_inputs)?;
        let in_hi = rd.f64s(n_inputs)?;
        let in_scale = rd.f64s(n_inputs)?;
        let w1 = rd.f64s(feature_dim * hidden)?;
        let w2 = rd.f64s(hidden * k)?;
        let stored: [u8; 32] = rd.bytes(32)?.try_into().unwrap();
        if rd.pos != mbuf.len() {
            return Err(fmt_err(format!(
                "model.bin has {} trailing bytes",
                mbuf.len() - rd.pos
            )));
        }
        let bbuf = read_file(dir, "basis.f64le")?;
        if sha256::sha256(&bbuf) != stored {
            return Err(Pen3Error::Hash(
                "basis.f64le sha256 does not match model.bin pin; artefact refused".into(),
            ));
        }
        let expect = k * r * 3 * 8;
        if bbuf.len() != expect {
            return Err(fmt_err(format!(
                "basis size {} does not match layout ({expect} bytes)",
                bbuf.len()
            )));
        }
        let basis: Vec<f64> = bbuf
            .chunks_exact(8)
            .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
            .collect();
        Ok(Pen3Artefact {
            region_verts: r,
            k,
            hidden,
            n_inputs,
            feature_dim,
            in_lo,
            in_hi,
            in_scale,
            w1,
            w2,
            basis,
            basis_sha256: stored,
        })
    }

    /// Feature expansion (SPEC.md): per input
    /// `[u, u^3, sin(pi u)]`, `u = x / in_scale`. Vanishes at 0.
    fn expand(&self, x: &[f64]) -> Vec<f64> {
        let mut out = Vec::with_capacity(self.feature_dim);
        let u: Vec<f64> = x
            .iter()
            .zip(self.in_scale.iter())
            .map(|(v, s)| v / s)
            .collect();
        out.extend_from_slice(&u);
        out.extend(u.iter().map(|v| v * v * v));
        out.extend(u.iter().map(|v| (std::f64::consts::PI * v).sin()));
        out
    }

    /// Pose -> basis weights. Refuses (PEN3-RANGE) on any
    /// non-finite input or any input outside its fitted range.
    pub fn weights(&self, x: &[f64; 9]) -> Result<Vec<f64>, Pen3Error> {
        for (i, &v) in x.iter().enumerate() {
            if !v.is_finite() {
                return Err(Pen3Error::Range(format!(
                    "input {i} is non-finite; evaluation refused"
                )));
            }
            if v < self.in_lo[i] || v > self.in_hi[i] {
                return Err(Pen3Error::Range(format!(
                    "input {i} value {v} outside fitted range [{}, {}]; \
                     extrapolation refused",
                    self.in_lo[i], self.in_hi[i]
                )));
            }
        }
        let feats = self.expand(x);
        let mut h = vec![0.0f64; self.hidden];
        for j in 0..self.hidden {
            let mut acc = 0.0f64;
            for (i, f) in feats.iter().enumerate() {
                acc += f * self.w1[i * self.hidden + j];
            }
            h[j] = acc.tanh();
        }
        let mut w = vec![0.0f64; self.k];
        for c in 0..self.k {
            let mut acc = 0.0f64;
            for j in 0..self.hidden {
                acc += h[j] * self.w2[j * self.k + c];
            }
            w[c] = acc;
        }
        Ok(w)
    }

    /// Pose -> delta field over the region (R x 3 f64, metres,
    /// bind frame): `sum_k w_k * B_k`.
    pub fn evaluate(&self, x: &[f64; 9]) -> Result<Vec<f64>, Pen3Error> {
        let w = self.weights(x)?;
        Ok(self.blend(&w))
    }

    /// Blend weights into a field (no range check; the caller
    /// owns the weights). Used by the gate harness's planted
    /// controls, which must evaluate sabotaged weight vectors.
    pub fn blend(&self, w: &[f64]) -> Vec<f64> {
        let r3 = self.region_verts * 3;
        let mut out = vec![0.0f64; r3];
        for (c, &wc) in w.iter().enumerate() {
            let base = c * r3;
            for v in 0..r3 {
                out[v] += wc * self.basis[base + v];
            }
        }
        out
    }

    /// The basis field for component `c` (R x 3).
    pub fn basis_field(&self, c: usize) -> &[f64] {
        let r3 = self.region_verts * 3;
        &self.basis[c * r3..(c + 1) * r3]
    }
}

/// Replay hash: SHA-256 over per-frame weight vectors'
/// little-endian bits, in frame order (SPEC.md). The parity
/// instrument between bundled copies of the evaluator.
pub fn replay_hash(weights_per_frame: &[Vec<f64>]) -> [u8; 32] {
    let mut buf = Vec::new();
    for w in weights_per_frame {
        for v in w {
            buf.extend_from_slice(&v.to_le_bytes());
        }
    }
    sha256::sha256(&buf)
}

/// Manifest facts the consumer-side pin check needs.
#[derive(Debug, Clone)]
pub struct ManifestPins {
    pub garment_glb_sha256: String,
    pub base_delta_sha256: String,
    pub basis_sha256: String,
    pub model_sha256: String,
    pub region_indices: Vec<u64>,
}

/// Read artefact.json and extract its pins (PEN3-FORMAT on a
/// malformed manifest).
pub fn manifest_pins(dir: &Path) -> Result<ManifestPins, Pen3Error> {
    let text = read_file(dir, "artefact.json")?;
    let doc: serde_json::Value = serde_json::from_slice(&text)
        .map_err(|e| fmt_err(format!("artefact.json is not valid JSON: {e}")))?;
    if doc["format"] != "posed-envelope/3" {
        return Err(fmt_err("artefact.json format is not posed-envelope/3"));
    }
    let get = |path: &[&str]| -> Result<String, Pen3Error> {
        let mut cur = &doc;
        for p in path {
            cur = &cur[p];
        }
        cur.as_str()
            .map(|s| s.to_string())
            .ok_or_else(|| fmt_err(format!("artefact.json missing string at {}", path.join("."))))
    };
    let region_indices = doc["region"]["indices"]
        .as_array()
        .ok_or_else(|| fmt_err("artefact.json region.indices missing"))?
        .iter()
        .map(|v| {
            v.as_u64()
                .ok_or_else(|| fmt_err("artefact.json region index not an integer"))
        })
        .collect::<Result<Vec<u64>, Pen3Error>>()?;
    Ok(ManifestPins {
        garment_glb_sha256: get(&["garment_glb_sha256"])?,
        base_delta_sha256: get(&["base_field", "delta_sha256"])?,
        basis_sha256: get(&["model", "basis_sha256"])?,
        model_sha256: get(&["model", "model_sha256"])?,
        region_indices,
    })
}

/// Consumer-side pin verification (SPEC.md): the artefact's
/// manifest pins against the garment GLB bytes and the /2
/// base field's delta hash, and the payload hashes against
/// the artefact's own files. PEN3-PIN on a garment/base
/// mismatch, PEN3-HASH on a payload mismatch.
pub fn verify_pins(
    dir: &Path,
    garment_bytes: &[u8],
    expected_delta_sha256: &str,
) -> Result<ManifestPins, Pen3Error> {
    let pins = manifest_pins(dir)?;
    let g = sha256::sha256(garment_bytes);
    let ghex = hex(&g);
    if ghex != pins.garment_glb_sha256 {
        return Err(Pen3Error::Pin(format!(
            "garment GLB sha256 {ghex} does not match manifest pin {}",
            pins.garment_glb_sha256
        )));
    }
    if expected_delta_sha256 != pins.base_delta_sha256 {
        return Err(Pen3Error::Pin(format!(
            "base-field delta_sha256 {expected_delta_sha256} does not match \
             manifest pin {}",
            pins.base_delta_sha256
        )));
    }
    let art = Pen3Artefact::load(dir)?;
    if hex(&art.basis_sha256) != pins.basis_sha256 {
        return Err(Pen3Error::Hash(
            "basis sha256 does not match manifest pin".into(),
        ));
    }
    let mbuf = read_file(dir, "model.bin")?;
    if hex(&sha256::sha256(&mbuf)) != pins.model_sha256 {
        return Err(Pen3Error::Hash(
            "model.bin sha256 does not match manifest pin".into(),
        ));
    }
    Ok(pins)
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}
