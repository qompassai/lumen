//! deform-eval: deterministic runtime evaluator for `deformer-approx/1`
//! frozen artefacts. Clean-room analogue of the ML-Deformer runtime shape:
//! a tiny MLP maps pose parameters to morph weights; the weights blend a
//! frozen SVD basis of per-vertex delta morphs. Evaluation is pure f64,
//! single-threaded, and byte-deterministic. The artefact's basis payload is
//! SHA-256-verified on load; any mismatch refuses by name (DEFORM-HASH).
//!
//! Payload DFA1 (Tranche 1): single input (elbow), single region.
//!   magic "DFA1" | u32 version | u32 region_verts R | u32 basis k | u32 hidden
//!   f64 theta_min | f64 theta_max
//!   f64 coeff_mean[k] | f64 coeff_std[k]
//!   f64 W1[3*hidden] | f64 b1[hidden] | f64 W2[hidden*k] | f64 b2[k]
//!   u8 basis_sha256[32]
//!
//! Payload DFA2 (Tranche 2): two inputs (elbow, shoulder) with a coupled
//! admissible envelope, per-region bases + MLPs (NMM-Local analogue).
//!   magic "DFA2" | u32 version | u32 n_inputs(=2)
//!   f64 theta_min | f64 theta_max | f64 phi_min | f64 phi_max
//!   f64 ext_knee | f64 ext_slope | f64 flex_knee | f64 flex_slope
//!   u32 feature_dim F | u32 hidden | u32 n_regions
//!   per region: u32 R | u32 k | f64 cmean[k] | f64 cstd[k]
//!               f64 W1[F*hidden] | f64 b1[hidden] | f64 W2[hidden*k] | f64 b2[k]
//!   u8 basis_sha256[32]   (over basis.f64le: per-region blocks concatenated)
//!
//! Range refusal is per-joint by name, plus a coupled-envelope refusal:
//! poses outside the trained envelope are refused (DEFORM-RANGE), never
//! extrapolated -- the estate strengthening over Unreal's silent failure.
//!
//! Payload DFA3 (Tranche 4a): two inputs (pose angle, contact phase),
//! per-region bases + MLPs. Contact is an explicit model input -- the
//! physiology carriage rule (contact deformation is carryable only when
//! contact state is declared as an input). No coupled envelope: the
//! contact phase is an independent declared input on [c_min, c_max].
//!   magic "DFA3" | u32 version | u32 n_inputs(=2)
//!   f64 theta_min | f64 theta_max | f64 c_min | f64 c_max
//!   u32 feature_dim F | u32 hidden | u32 n_regions
//!   per region: u32 R | u32 k | f64 cmean[k] | f64 cstd[k]
//!               f64 W1[F*hidden] | f64 b1[hidden] | f64 W2[hidden*k] | f64 b2[k]
//!   u8 basis_sha256[32]
//! Features are the DFA2 8-feature shape with x2 = normalised contact.
//!
//! Payload DFA4 (Tranche 4b): exemplar retrieval (the Nearest-Neighbor
//! model analogue). No MLP: a frozen exemplar set of (pose, delta field)
//! pairs; evaluation returns the field of the nearest exemplar in
//! weighted normalised pose distance, ties broken by lowest index.
//!   magic "DFA4" | u32 version | u32 n_inputs (1|2)
//!   per input: f64 min | f64 max | f64 dist_scale
//!   u32 n_exemplars E | u32 n_regions
//!   per region: u32 R
//!   f64 poses[E * n_inputs]        (exemplar-major)
//!   u8 basis_sha256[32]  (over basis.f64le: for e in E, for each region,
//!                         that region's R*3 field for exemplar e)

mod sha256;

use std::env;
use std::fs;
use std::process::exit;

fn refuse(code: &str, msg: &str) -> ! {
    eprintln!("{code}: {msg}");
    exit(2);
}

struct Reader<'a> {
    buf: &'a [u8],
    pos: usize,
}
impl<'a> Reader<'a> {
    fn u32(&mut self) -> u32 {
        let v = u32::from_le_bytes(self.buf[self.pos..self.pos + 4].try_into().unwrap());
        self.pos += 4;
        v
    }
    fn f64(&mut self) -> f64 {
        let v = f64::from_le_bytes(self.buf[self.pos..self.pos + 8].try_into().unwrap());
        self.pos += 8;
        v
    }
    fn f64s(&mut self, n: usize) -> Vec<f64> {
        (0..n).map(|_| self.f64()).collect()
    }
    fn bytes(&mut self, n: usize) -> &'a [u8] {
        let s = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        s
    }
}

fn read_model_bytes(dir: &str) -> Vec<u8> {
    let mpath = format!("{dir}/model.bin");
    fs::read(&mpath)
        .unwrap_or_else(|e| refuse("DEFORM-FORMAT", &format!("cannot read {mpath}: {e}")))
}

fn read_basis(dir: &str, stored_hash: &[u8; 32], expect_len: usize) -> Vec<f64> {
    let bpath = format!("{dir}/basis.f64le");
    let bbuf = fs::read(&bpath)
        .unwrap_or_else(|e| refuse("DEFORM-FORMAT", &format!("cannot read {bpath}: {e}")));
    if sha256::sha256(&bbuf) != *stored_hash {
        refuse("DEFORM-HASH", "basis.f64le sha256 does not match model.bin pin; artefact refused");
    }
    if bbuf.len() != expect_len {
        refuse("DEFORM-FORMAT", &format!(
            "basis size {} does not match layout ({} bytes)", bbuf.len(), expect_len));
    }
    bbuf.chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect()
}

// ---------------- DFA1 (Tranche 1) ----------------

struct Model {
    r: usize,
    k: usize,
    hidden: usize,
    theta_min: f64,
    theta_max: f64,
    cmean: Vec<f64>,
    cstd: Vec<f64>,
    w1: Vec<f64>,
    b1: Vec<f64>,
    w2: Vec<f64>,
    b2: Vec<f64>,
    basis: Vec<f64>,
}

fn load(dir: &str) -> Model {
    let mbuf = read_model_bytes(dir);
    if mbuf.len() < 20 || &mbuf[0..4] != b"DFA1" {
        refuse("DEFORM-FORMAT", "model.bin magic mismatch (expected DFA1)");
    }
    let mut rd = Reader { buf: &mbuf, pos: 4 };
    let version = rd.u32();
    if version != 1 {
        refuse("DEFORM-FORMAT", &format!("unsupported model.bin version {version}"));
    }
    let r = rd.u32() as usize;
    let k = rd.u32() as usize;
    let hidden = rd.u32() as usize;
    let theta_min = rd.f64();
    let theta_max = rd.f64();
    let cmean = rd.f64s(k);
    let cstd = rd.f64s(k);
    let w1 = rd.f64s(3 * hidden);
    let b1 = rd.f64s(hidden);
    let w2 = rd.f64s(hidden * k);
    let b2 = rd.f64s(k);
    let stored_hash: [u8; 32] = rd.bytes(32).try_into().unwrap();
    let basis = read_basis(dir, &stored_hash, k * r * 3 * 8);
    Model { r, k, hidden, theta_min, theta_max, cmean, cstd, w1, b1, w2, b2, basis }
}

fn mlp(feats: &[f64], hidden: usize, k: usize, w1: &[f64], b1: &[f64],
       w2: &[f64], b2: &[f64], cmean: &[f64], cstd: &[f64]) -> Vec<f64> {
    let d = feats.len();
    let mut h = vec![0.0f64; hidden];
    for j in 0..hidden {
        let mut acc = b1[j];
        for i in 0..d {
            acc += feats[i] * w1[i * hidden + j];
        }
        h[j] = acc.tanh();
    }
    let mut coeff = vec![0.0f64; k];
    for i in 0..k {
        let mut acc = b2[i];
        for j in 0..hidden {
            acc += h[j] * w2[j * k + i];
        }
        coeff[i] = acc * cstd[i] + cmean[i];
    }
    coeff
}

fn blend(coeff: &[f64], basis: &[f64], r: usize) -> Vec<f64> {
    let mut out = vec![0.0f64; r * 3];
    for (i, &c) in coeff.iter().enumerate() {
        let base = i * r * 3;
        for v in 0..r * 3 {
            out[v] += c * basis[base + v];
        }
    }
    out
}

fn evaluate(m: &Model, theta_deg: f64) -> Vec<f64> {
    if !(m.theta_min..=m.theta_max).contains(&theta_deg) {
        refuse("DEFORM-RANGE", &format!(
            "theta {theta_deg} outside trained range [{}, {}]; extrapolation refused",
            m.theta_min, m.theta_max));
    }
    let span = m.theta_max - m.theta_min;
    let x = (theta_deg - m.theta_min) / span;
    let feats = [x, (std::f64::consts::PI * x).sin(), x * x];
    let coeff = mlp(&feats, m.hidden, m.k, &m.w1, &m.b1, &m.w2, &m.b2, &m.cmean, &m.cstd);
    blend(&coeff, &m.basis, m.r)
}

// ---------------- DFA2 (Tranche 2) ----------------

struct Region2 {
    r: usize,
    k: usize,
    cmean: Vec<f64>,
    cstd: Vec<f64>,
    w1: Vec<f64>,
    b1: Vec<f64>,
    w2: Vec<f64>,
    b2: Vec<f64>,
    basis_off: usize, // element offset into the shared basis vector
}

struct Model2 {
    theta_min: f64,
    theta_max: f64,
    phi_min: f64,
    phi_max: f64,
    ext_knee: f64,
    ext_slope: f64,
    flex_knee: f64,
    flex_slope: f64,
    fdim: usize,
    hidden: usize,
    regions: Vec<Region2>,
    basis: Vec<f64>,
}

fn load2(dir: &str) -> Model2 {
    let mbuf = read_model_bytes(dir);
    if mbuf.len() < 20 || &mbuf[0..4] != b"DFA2" {
        refuse("DEFORM-FORMAT", "model.bin magic mismatch (expected DFA2)");
    }
    let mut rd = Reader { buf: &mbuf, pos: 4 };
    let version = rd.u32();
    if version != 2 {
        refuse("DEFORM-FORMAT", &format!("unsupported DFA2 version {version}"));
    }
    let n_inputs = rd.u32();
    if n_inputs != 2 {
        refuse("DEFORM-FORMAT", &format!("DFA2 expects 2 inputs, got {n_inputs}"));
    }
    let theta_min = rd.f64();
    let theta_max = rd.f64();
    let phi_min = rd.f64();
    let phi_max = rd.f64();
    let ext_knee = rd.f64();
    let ext_slope = rd.f64();
    let flex_knee = rd.f64();
    let flex_slope = rd.f64();
    let fdim = rd.u32() as usize;
    let hidden = rd.u32() as usize;
    let n_regions = rd.u32() as usize;
    let mut regions = Vec::new();
    let mut total_f64 = 0usize;
    let mut off = 0usize;
    for _ in 0..n_regions {
        let r = rd.u32() as usize;
        let k = rd.u32() as usize;
        let cmean = rd.f64s(k);
        let cstd = rd.f64s(k);
        let w1 = rd.f64s(fdim * hidden);
        let b1 = rd.f64s(hidden);
        let w2 = rd.f64s(hidden * k);
        let b2 = rd.f64s(k);
        regions.push(Region2 { r, k, cmean, cstd, w1, b1, w2, b2, basis_off: off });
        off += k * r * 3;
        total_f64 += k * r * 3;
    }
    let stored_hash: [u8; 32] = rd.bytes(32).try_into().unwrap();
    let basis = read_basis(dir, &stored_hash, total_f64 * 8);
    Model2 { theta_min, theta_max, phi_min, phi_max, ext_knee, ext_slope,
             flex_knee, flex_slope, fdim, hidden, regions, basis }
}

fn theta_limit(m: &Model2, phi: f64) -> f64 {
    let mut lim = m.theta_max;
    if phi < -m.ext_knee {
        lim -= m.ext_slope * (-phi - m.ext_knee);
    }
    if phi > m.flex_knee {
        lim -= m.flex_slope * (phi - m.flex_knee);
    }
    lim
}

fn features2(m: &Model2, theta: f64, phi: f64) -> [f64; 8] {
    let x1 = (theta - m.theta_min) / (m.theta_max - m.theta_min);
    let x2 = (phi - m.phi_min) / (m.phi_max - m.phi_min);
    let s1 = (std::f64::consts::PI * x1).sin();
    [x1, s1, x1 * x1, x2, (std::f64::consts::PI * x2).sin(), x2 * x2,
     x1 * x2, s1 * x2]
}

/// Returns concatenated per-region delta blocks, in region order.
fn evaluate2(m: &Model2, theta: f64, phi: f64) -> Vec<f64> {
    if !theta.is_finite() || !phi.is_finite() {
        refuse("DEFORM-RANGE", "non-finite pose input refused");
    }
    if !(m.theta_min..=m.theta_max).contains(&theta) {
        refuse("DEFORM-RANGE", &format!(
            "elbow_flexion_deg {theta} outside trained range [{}, {}]; extrapolation refused",
            m.theta_min, m.theta_max));
    }
    if !(m.phi_min..=m.phi_max).contains(&phi) {
        refuse("DEFORM-RANGE", &format!(
            "shoulder_flexion_deg {phi} outside trained range [{}, {}]; extrapolation refused",
            m.phi_min, m.phi_max));
    }
    let lim = theta_limit(m, phi);
    if theta > lim + 1e-9 {
        refuse("DEFORM-RANGE", &format!(
            "coupled envelope: elbow_flexion_deg {theta} with shoulder_flexion_deg {phi} \
             exceeds the biarticular limit {lim:.1} for that shoulder angle; refused"));
    }
    let feats = features2(m, theta, phi);
    if feats.len() != m.fdim {
        refuse("DEFORM-FORMAT", "feature dimension mismatch");
    }
    let mut out = Vec::new();
    for reg in &m.regions {
        let coeff = mlp(&feats, m.hidden, reg.k, &reg.w1, &reg.b1, &reg.w2,
                        &reg.b2, &reg.cmean, &reg.cstd);
        let blk = blend(&coeff, &m.basis[reg.basis_off..reg.basis_off + reg.k * reg.r * 3], reg.r);
        out.extend_from_slice(&blk);
    }
    out
}

// ---------------- DFA3 (Tranche 4a: contact-phase input) ----------------

struct Model3 {
    theta_min: f64,
    theta_max: f64,
    c_min: f64,
    c_max: f64,
    fdim: usize,
    hidden: usize,
    regions: Vec<Region2>,
    basis: Vec<f64>,
}

fn load3(dir: &str) -> Model3 {
    let mbuf = read_model_bytes(dir);
    if mbuf.len() < 20 || &mbuf[0..4] != b"DFA3" {
        refuse("DEFORM-FORMAT", "model.bin magic mismatch (expected DFA3)");
    }
    let mut rd = Reader { buf: &mbuf, pos: 4 };
    let version = rd.u32();
    if version != 3 {
        refuse("DEFORM-FORMAT", &format!("unsupported DFA3 version {version}"));
    }
    let n_inputs = rd.u32();
    if n_inputs != 2 {
        refuse("DEFORM-FORMAT", &format!("DFA3 expects 2 inputs, got {n_inputs}"));
    }
    let theta_min = rd.f64();
    let theta_max = rd.f64();
    let c_min = rd.f64();
    let c_max = rd.f64();
    let fdim = rd.u32() as usize;
    let hidden = rd.u32() as usize;
    let n_regions = rd.u32() as usize;
    let mut regions = Vec::new();
    let mut total_f64 = 0usize;
    let mut off = 0usize;
    for _ in 0..n_regions {
        let r = rd.u32() as usize;
        let k = rd.u32() as usize;
        let cmean = rd.f64s(k);
        let cstd = rd.f64s(k);
        let w1 = rd.f64s(fdim * hidden);
        let b1 = rd.f64s(hidden);
        let w2 = rd.f64s(hidden * k);
        let b2 = rd.f64s(k);
        regions.push(Region2 { r, k, cmean, cstd, w1, b1, w2, b2, basis_off: off });
        off += k * r * 3;
        total_f64 += k * r * 3;
    }
    let stored_hash: [u8; 32] = rd.bytes(32).try_into().unwrap();
    let basis = read_basis(dir, &stored_hash, total_f64 * 8);
    Model3 { theta_min, theta_max, c_min, c_max, fdim, hidden, regions, basis }
}

/// Returns concatenated per-region delta blocks, in region order.
fn evaluate3(m: &Model3, theta: f64, contact: f64) -> Vec<f64> {
    if !theta.is_finite() || !contact.is_finite() {
        refuse("DEFORM-RANGE", "non-finite input refused");
    }
    if !(m.theta_min..=m.theta_max).contains(&theta) {
        refuse("DEFORM-RANGE", &format!(
            "pose_deg {theta} outside trained range [{}, {}]; extrapolation refused",
            m.theta_min, m.theta_max));
    }
    if !(m.c_min..=m.c_max).contains(&contact) {
        refuse("DEFORM-RANGE", &format!(
            "contact_phase {contact} outside trained range [{}, {}]; extrapolation refused",
            m.c_min, m.c_max));
    }
    let x1 = (theta - m.theta_min) / (m.theta_max - m.theta_min);
    let x2 = (contact - m.c_min) / (m.c_max - m.c_min);
    let s1 = (std::f64::consts::PI * x1).sin();
    let feats = [x1, s1, x1 * x1, x2, (std::f64::consts::PI * x2).sin(), x2 * x2,
                 x1 * x2, s1 * x2];
    if feats.len() != m.fdim {
        refuse("DEFORM-FORMAT", "feature dimension mismatch");
    }
    let mut out = Vec::new();
    for reg in &m.regions {
        let coeff = mlp(&feats, m.hidden, reg.k, &reg.w1, &reg.b1, &reg.w2,
                        &reg.b2, &reg.cmean, &reg.cstd);
        let blk = blend(&coeff, &m.basis[reg.basis_off..reg.basis_off + reg.k * reg.r * 3], reg.r);
        out.extend_from_slice(&blk);
    }
    out
}

// ---------------- DFA4 (Tranche 4b: exemplar retrieval) ----------------

struct Model4 {
    n_inputs: usize,
    mins: Vec<f64>,
    maxs: Vec<f64>,
    scales: Vec<f64>,
    n_exemplars: usize,
    region_sizes: Vec<usize>,
    poses: Vec<f64>, // exemplar-major: E * n_inputs
    basis: Vec<f64>, // exemplar-major: for e, for each region, R*3
}

fn load4(dir: &str) -> Model4 {
    let mbuf = read_model_bytes(dir);
    if mbuf.len() < 20 || &mbuf[0..4] != b"DFA4" {
        refuse("DEFORM-FORMAT", "model.bin magic mismatch (expected DFA4)");
    }
    let mut rd = Reader { buf: &mbuf, pos: 4 };
    let version = rd.u32();
    if version != 4 {
        refuse("DEFORM-FORMAT", &format!("unsupported DFA4 version {version}"));
    }
    let n_inputs = rd.u32() as usize;
    if n_inputs != 1 && n_inputs != 2 {
        refuse("DEFORM-FORMAT", &format!("DFA4 expects 1 or 2 inputs, got {n_inputs}"));
    }
    let mut mins = Vec::new();
    let mut maxs = Vec::new();
    let mut scales = Vec::new();
    for _ in 0..n_inputs {
        mins.push(rd.f64());
        maxs.push(rd.f64());
        scales.push(rd.f64());
    }
    let n_exemplars = rd.u32() as usize;
    let n_regions = rd.u32() as usize;
    let mut region_sizes = Vec::new();
    let mut total_f64 = 0usize;
    for _ in 0..n_regions {
        let r = rd.u32() as usize;
        region_sizes.push(r);
        total_f64 += r * 3;
    }
    let poses = rd.f64s(n_exemplars * n_inputs);
    let stored_hash: [u8; 32] = rd.bytes(32).try_into().unwrap();
    let basis = read_basis(dir, &stored_hash, n_exemplars * total_f64 * 8);
    Model4 { n_inputs, mins, maxs, scales, n_exemplars, region_sizes, poses, basis }
}

/// Returns the nearest exemplar's concatenated per-region delta blocks.
fn evaluate4(m: &Model4, query: &[f64]) -> Vec<f64> {
    if query.len() != m.n_inputs {
        refuse("DEFORM-FORMAT", "query input count mismatch");
    }
    for i in 0..m.n_inputs {
        let v = query[i];
        if !v.is_finite() {
            refuse("DEFORM-RANGE", "non-finite input refused");
        }
        if !(m.mins[i]..=m.maxs[i]).contains(&v) {
            refuse("DEFORM-RANGE", &format!(
                "input_{i} {v} outside trained range [{}, {}]; extrapolation refused",
                m.mins[i], m.maxs[i]));
        }
    }
    let per_exemplar: usize = m.region_sizes.iter().map(|r| r * 3).sum();
    let mut best = 0usize;
    let mut best_d = f64::INFINITY;
    for e in 0..m.n_exemplars {
        let mut d = 0.0f64;
        for i in 0..m.n_inputs {
            let diff = (query[i] - m.poses[e * m.n_inputs + i]) * m.scales[i];
            d += diff * diff;
        }
        if d < best_d {
            best_d = d;
            best = e;
        }
    }
    let start = best * per_exemplar;
    m.basis[start..start + per_exemplar].to_vec()
}

// ---------------- shared ----------------

fn write_f64le(path: &str, data: &[f64]) {
    let mut buf = Vec::with_capacity(data.len() * 8);
    for v in data {
        buf.extend_from_slice(&v.to_le_bytes());
    }
    fs::write(path, buf).unwrap_or_else(|e| refuse("DEFORM-IO", &format!("cannot write {path}: {e}")));
}

fn parse_f64(s: &str, what: &str) -> f64 {
    s.parse().unwrap_or_else(|_| refuse("DEFORM-FORMAT", &format!("{what} not a number")))
}

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() < 2 {
        eprintln!("usage: deform-eval <info|eval|sweep|info2|eval2|sweep2|info3|eval3|sweep3|info4|eval4|sweep4> ...");
        exit(64);
    }
    match args[1].as_str() {
        "info" => {
            let m = load(&args[2]);
            println!("deformer-approx/1 DFA1 artefact: R={} verts, k={} basis morphs, hidden={}, range=[{}, {}] deg",
                     m.r, m.k, m.hidden, m.theta_min, m.theta_max);
        }
        "eval" => {
            let m = load(&args[2]);
            let theta = parse_f64(&args[3], "theta");
            let out = evaluate(&m, theta);
            write_f64le(&args[4], &out);
            println!("wrote {} deltas ({} verts) for theta={}", out.len(), m.r, theta);
        }
        "sweep" => {
            let m = load(&args[2]);
            let grid = fs::read_to_string(&args[3])
                .unwrap_or_else(|e| refuse("DEFORM-IO", &format!("cannot read grid: {e}")));
            let mut all = Vec::new();
            let mut n = 0usize;
            for line in grid.lines() {
                let line = line.trim();
                if line.is_empty() { continue; }
                let theta = parse_f64(line, "grid line");
                all.extend_from_slice(&evaluate(&m, theta));
                n += 1;
            }
            write_f64le(&args[4], &all);
            println!("swept {n} thetas x {} verts", m.r);
        }
        "info2" => {
            let m = load2(&args[2]);
            let desc: Vec<String> = m.regions.iter()
                .map(|r| format!("R={} k={}", r.r, r.k)).collect();
            println!("deformer-approx/1 DFA2 artefact: elbow=[{}, {}], shoulder=[{}, {}], regions=[{}]",
                     m.theta_min, m.theta_max, m.phi_min, m.phi_max, desc.join(", "));
        }
        "eval2" => {
            let m = load2(&args[2]);
            let theta = parse_f64(&args[3], "theta");
            let phi = parse_f64(&args[4], "phi");
            let out = evaluate2(&m, theta, phi);
            write_f64le(&args[5], &out);
            println!("wrote {} deltas ({} region verts) for theta={} phi={}",
                     out.len(), m.regions.iter().map(|r| r.r).sum::<usize>(), theta, phi);
        }
        "sweep2" => {
            let m = load2(&args[2]);
            let grid = fs::read_to_string(&args[3])
                .unwrap_or_else(|e| refuse("DEFORM-IO", &format!("cannot read grid: {e}")));
            let mut all = Vec::new();
            let mut n = 0usize;
            for line in grid.lines() {
                let line = line.trim();
                if line.is_empty() { continue; }
                let mut it = line.split_whitespace();
                let theta = parse_f64(it.next().unwrap_or(""), "grid theta");
                let phi = parse_f64(it.next().unwrap_or(""), "grid phi");
                all.extend_from_slice(&evaluate2(&m, theta, phi));
                n += 1;
            }
            write_f64le(&args[4], &all);
            println!("swept {n} poses x {} region verts",
                     m.regions.iter().map(|r| r.r).sum::<usize>());
        }
        "info3" => {
            let m = load3(&args[2]);
            let desc: Vec<String> = m.regions.iter()
                .map(|r| format!("R={} k={}", r.r, r.k)).collect();
            println!("deformer-approx/1 DFA3 artefact: pose=[{}, {}], contact=[{}, {}], regions=[{}]",
                     m.theta_min, m.theta_max, m.c_min, m.c_max, desc.join(", "));
        }
        "eval3" => {
            let m = load3(&args[2]);
            let theta = parse_f64(&args[3], "theta");
            let contact = parse_f64(&args[4], "contact");
            let out = evaluate3(&m, theta, contact);
            write_f64le(&args[5], &out);
            println!("wrote {} deltas ({} region verts) for theta={} contact={}",
                     out.len(), m.regions.iter().map(|r| r.r).sum::<usize>(), theta, contact);
        }
        "sweep3" => {
            let m = load3(&args[2]);
            let grid = fs::read_to_string(&args[3])
                .unwrap_or_else(|e| refuse("DEFORM-IO", &format!("cannot read grid: {e}")));
            let mut all = Vec::new();
            let mut n = 0usize;
            for line in grid.lines() {
                let line = line.trim();
                if line.is_empty() { continue; }
                let mut it = line.split_whitespace();
                let theta = parse_f64(it.next().unwrap_or(""), "grid theta");
                let contact = parse_f64(it.next().unwrap_or(""), "grid contact");
                all.extend_from_slice(&evaluate3(&m, theta, contact));
                n += 1;
            }
            write_f64le(&args[4], &all);
            println!("swept {n} poses x {} region verts",
                     m.regions.iter().map(|r| r.r).sum::<usize>());
        }
        "info4" => {
            let m = load4(&args[2]);
            let ranges: Vec<String> = (0..m.n_inputs)
                .map(|i| format!("[{}, {}]", m.mins[i], m.maxs[i])).collect();
            let desc: Vec<String> = m.region_sizes.iter()
                .map(|r| format!("R={r}")).collect();
            println!("deformer-approx/1 DFA4 artefact: inputs={}, ranges=[{}], exemplars={}, regions=[{}]",
                     m.n_inputs, ranges.join(", "), m.n_exemplars, desc.join(", "));
        }
        "eval4" => {
            let m = load4(&args[2]);
            let query: Vec<f64> = args[3..args.len() - 1].iter()
                .map(|s| parse_f64(s, "query input")).collect();
            let out = evaluate4(&m, &query);
            write_f64le(&args[args.len() - 1], &out);
            println!("wrote {} deltas ({} region verts) for query {:?}",
                     out.len(), m.region_sizes.iter().sum::<usize>(), query);
        }
        "sweep4" => {
            let m = load4(&args[2]);
            let grid = fs::read_to_string(&args[3])
                .unwrap_or_else(|e| refuse("DEFORM-IO", &format!("cannot read grid: {e}")));
            let mut all = Vec::new();
            let mut n = 0usize;
            for line in grid.lines() {
                let line = line.trim();
                if line.is_empty() { continue; }
                let query: Vec<f64> = line.split_whitespace()
                    .map(|s| parse_f64(s, "grid input")).collect();
                all.extend_from_slice(&evaluate4(&m, &query));
                n += 1;
            }
            write_f64le(&args[4], &all);
            println!("swept {n} poses x {} region verts",
                     m.region_sizes.iter().sum::<usize>());
        }
        other => {
            eprintln!("unknown subcommand {other}");
            exit(64);
        }
    }
}
