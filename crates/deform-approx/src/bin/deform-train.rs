//! deform-train: the hardened offline trainer for `deformer-approx/1`.
//!
//! This binary is the T3-remainder hardening of the programme's trainer,
//! landed with Tranches 4/5: the Python trainers of Tranches 1/2 proved
//! the mechanism; this is the trainer of record. It consumes a training
//! package produced by a teacher/sampler pair and freezes an artefact.
//! Teachers stay lane-local Python (they are per-programme instruments);
//! the package boundary is where hardening lives:
//!
//!   package/
//!     train.json            spec (schema enforced; see below)
//!     poses.f64le           N x n_inputs f64, row-major
//!     samples.f64le         per-region blocks: N x (R*3) f64 each
//!     validation_poses.f64le  Nv x n_inputs
//!     validation.f64le      per-region blocks: Nv x (R*3) f64 each
//!
//! Every file is sha256-pinned in the spec and verified before use.
//! Every malformed input refuses BY NAME (TRAIN-* codes, exit 2) --
//! nothing is silently repaired, coerced, or extrapolated. Training is
//! deterministic: fixed-seed PRNG (SplitMix64 + Box-Muller), f64,
//! single-threaded, fixed-order Jacobi eigendecomposition; a twin run
//! over the same package produces byte-identical artefacts.
//!
//! Classes: DFA1 (1 input, MLP), DFA2 (2 inputs + coupled envelope,
//! per-region MLP), DFA3 (2 inputs: pose + contact phase, per-region
//! MLP), DFA4 (exemplar retrieval; no MLP -- the frozen exemplar set IS
//! the model, validated and gate-checked the same way).
//!
//! Basis path (MLP classes): the SVD basis comes from the covariance
//! C = D^T D by default (Jacobi cost ~ region^3). A package may opt
//! into the Gram side with "svd_path": "gram" -- eigendecompose
//! G = D D^T (cost ~ samples^3) and recover the same right singular
//! vectors as v = D^T u / sqrt(lambda) (zero-energy components
//! beyond the field's rank are completed with a fixed orthonormal
//! complement, where the covariance path carries arbitrary null
//! vectors). For a region whose dimension
//! dwarfs the sample count (alma A: 8,928 vs 2,365) that is the
//! difference between hours and minutes. The selection is recorded
//! in the artefact manifest when "gram" is chosen; the default path
//! is untouched, so existing packages retrain byte-identically.
//!
//! The ladder gate runs on the package's validation split. Admission of
//! record remains the independent harness (programme check*.py), which
//! measures held-out poses the trainer never sees.

use std::env;
use std::fs;
use std::process::exit;

#[path = "../sha256.rs"]
mod sha256;

fn refuse(code: &str, msg: &str) -> ! {
    eprintln!("{code}: {msg}");
    exit(2);
}

// ---------------- minimal strict JSON ----------------

#[derive(Clone, Debug)]
enum Json {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

struct JParser<'a> {
    b: &'a [u8],
    pos: usize,
}

impl<'a> JParser<'a> {
    fn ws(&mut self) {
        while self.pos < self.b.len() && matches!(self.b[self.pos], b' ' | b'\t' | b'\n' | b'\r') {
            self.pos += 1;
        }
    }
    fn peek(&mut self) -> u8 {
        self.ws();
        if self.pos >= self.b.len() {
            refuse("TRAIN-FORMAT", "train.json: unexpected end of input");
        }
        self.b[self.pos]
    }
    fn value(&mut self) -> Json {
        match self.peek() {
            b'{' => {
                self.pos += 1;
                let mut out = Vec::new();
                if self.peek() == b'}' {
                    self.pos += 1;
                    return Json::Obj(out);
                }
                loop {
                    let k = match self.value() {
                        Json::Str(s) => s,
                        _ => refuse("TRAIN-FORMAT", "train.json: object key is not a string"),
                    };
                    if self.peek() != b':' {
                        refuse("TRAIN-FORMAT", "train.json: expected ':' in object");
                    }
                    self.pos += 1;
                    let v = self.value();
                    out.push((k, v));
                    match self.peek() {
                        b',' => { self.pos += 1; }
                        b'}' => { self.pos += 1; return Json::Obj(out); }
                        _ => refuse("TRAIN-FORMAT", "train.json: expected ',' or '}' in object"),
                    }
                }
            }
            b'[' => {
                self.pos += 1;
                let mut out = Vec::new();
                if self.peek() == b']' {
                    self.pos += 1;
                    return Json::Arr(out);
                }
                loop {
                    let v = self.value();
                    out.push(v);
                    match self.peek() {
                        b',' => { self.pos += 1; }
                        b']' => { self.pos += 1; return Json::Arr(out); }
                        _ => refuse("TRAIN-FORMAT", "train.json: expected ',' or ']' in array"),
                    }
                }
            }
            b'"' => {
                self.pos += 1;
                let mut s = String::new();
                loop {
                    if self.pos >= self.b.len() {
                        refuse("TRAIN-FORMAT", "train.json: unterminated string");
                    }
                    let c = self.b[self.pos];
                    self.pos += 1;
                    match c {
                        b'"' => return Json::Str(s),
                        b'\\' => {
                            if self.pos >= self.b.len() {
                                refuse("TRAIN-FORMAT", "train.json: unterminated escape");
                            }
                            let e = self.b[self.pos];
                            self.pos += 1;
                            match e {
                                b'"' => s.push('"'),
                                b'\\' => s.push('\\'),
                                b'/' => s.push('/'),
                                b'n' => s.push('\n'),
                                b't' => s.push('\t'),
                                b'r' => s.push('\r'),
                                b'b' => s.push('\u{0008}'),
                                b'f' => s.push('\u{000C}'),
                                b'u' => {
                                    if self.pos + 4 > self.b.len() {
                                        refuse("TRAIN-FORMAT", "train.json: short \\u escape");
                                    }
                                    let hex = std::str::from_utf8(&self.b[self.pos..self.pos + 4])
                                        .unwrap_or_else(|_| refuse("TRAIN-FORMAT", "train.json: bad \\u escape"));
                                    let cp = u32::from_str_radix(hex, 16)
                                        .unwrap_or_else(|_| refuse("TRAIN-FORMAT", "train.json: bad \\u escape"));
                                    self.pos += 4;
                                    s.push(char::from_u32(cp).unwrap_or('\u{FFFD}'));
                                }
                                _ => refuse("TRAIN-FORMAT", "train.json: unknown escape"),
                            }
                        }
                        _ => {
                            // copy the full UTF-8 sequence verbatim
                            let start = self.pos - 1;
                            let mut end = self.pos;
                            if c >= 0x80 {
                                while end < self.b.len() && (self.b[end] & 0xC0) == 0x80 {
                                    end += 1;
                                }
                            }
                            match std::str::from_utf8(&self.b[start..end]) {
                                Ok(st) => { s.push_str(st); self.pos = end; }
                                Err(_) => refuse("TRAIN-FORMAT", "train.json: invalid UTF-8 in string"),
                            }
                        }
                    }
                }
            }
            b't' => { self.lit("true"); Json::Bool(true) }
            b'f' => { self.lit("false"); Json::Bool(false) }
            b'n' => { self.lit("null"); Json::Null }
            _ => {
                let start = self.pos;
                while self.pos < self.b.len()
                    && matches!(self.b[self.pos], b'0'..=b'9' | b'-' | b'+' | b'.' | b'e' | b'E') {
                    self.pos += 1;
                }
                let txt = std::str::from_utf8(&self.b[start..self.pos])
                    .unwrap_or_else(|_| refuse("TRAIN-FORMAT", "train.json: bad number"));
                match txt.parse::<f64>() {
                    Ok(v) => Json::Num(v),
                    Err(_) => refuse("TRAIN-FORMAT", &format!("train.json: bad number '{txt}'")),
                }
            }
        }
    }
    fn lit(&mut self, word: &str) {
        if self.b.len() - self.pos < word.len()
            || &self.b[self.pos..self.pos + word.len()] != word.as_bytes() {
            refuse("TRAIN-FORMAT", &format!("train.json: expected '{word}'"));
        }
        self.pos += word.len();
    }
}

fn json_parse(text: &str) -> Json {
    let mut p = JParser { b: text.as_bytes(), pos: 0 };
    let v = p.value();
    p.ws();
    if p.pos != p.b.len() {
        refuse("TRAIN-FORMAT", "train.json: trailing content after document");
    }
    v
}

fn esc(s: &str, out: &mut String) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn fmt_num(v: f64) -> String {
    if v == v.trunc() && v.abs() < 1e15 {
        format!("{}", v as i64)
    } else {
        format!("{v}")
    }
}

fn json_write(v: &Json, indent: usize, out: &mut String) {
    match v {
        Json::Null => out.push_str("null"),
        Json::Bool(b) => out.push_str(if *b { "true" } else { "false" }),
        Json::Num(n) => out.push_str(&fmt_num(*n)),
        Json::Str(s) => esc(s, out),
        Json::Arr(items) => {
            if items.is_empty() {
                out.push_str("[]");
                return;
            }
            out.push_str("[\n");
            for (i, it) in items.iter().enumerate() {
                out.push_str(&" ".repeat(indent + 1));
                json_write(it, indent + 1, out);
                if i + 1 < items.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(indent));
            out.push(']');
        }
        Json::Obj(pairs) => {
            if pairs.is_empty() {
                out.push_str("{}");
                return;
            }
            let mut sorted: Vec<&(String, Json)> = pairs.iter().collect();
            sorted.sort_by(|a, b| a.0.cmp(&b.0));
            out.push_str("{\n");
            for (i, (k, val)) in sorted.iter().enumerate() {
                out.push_str(&" ".repeat(indent + 1));
                esc(k, out);
                out.push_str(": ");
                json_write(val, indent + 1, out);
                if i + 1 < sorted.len() {
                    out.push(',');
                }
                out.push('\n');
            }
            out.push_str(&" ".repeat(indent));
            out.push('}');
        }
    }
}

fn obj_get<'a>(v: &'a Json, key: &str) -> Option<&'a Json> {
    match v {
        Json::Obj(pairs) => pairs.iter().find(|(k, _)| k == key).map(|(_, val)| val),
        _ => None,
    }
}

fn req<'a>(v: &'a Json, key: &str) -> &'a Json {
    obj_get(v, key).unwrap_or_else(|| {
        refuse("TRAIN-FORMAT", &format!("train.json: missing required field '{key}'"))
    })
}

fn as_obj<'a>(v: &'a Json, what: &str) -> &'a Vec<(String, Json)> {
    match v {
        Json::Obj(p) => p,
        _ => refuse("TRAIN-FORMAT", &format!("train.json: '{what}' is not an object")),
    }
}

fn as_arr<'a>(v: &'a Json, what: &str) -> &'a Vec<Json> {
    match v {
        Json::Arr(a) => a,
        _ => refuse("TRAIN-FORMAT", &format!("train.json: '{what}' is not an array")),
    }
}

fn as_str<'a>(v: &'a Json, what: &str) -> &'a str {
    match v {
        Json::Str(s) => s,
        _ => refuse("TRAIN-FORMAT", &format!("train.json: '{what}' is not a string")),
    }
}

fn as_num(v: &Json, what: &str) -> f64 {
    match v {
        Json::Num(n) => *n,
        _ => refuse("TRAIN-FORMAT", &format!("train.json: '{what}' is not a number")),
    }
}

fn as_usize(v: &Json, what: &str) -> usize {
    let n = as_num(v, what);
    if n < 0.0 || n != n.trunc() || n > 1e12 {
        refuse("TRAIN-SPEC", &format!("train.json: '{what}' must be a non-negative integer, got {n}"));
    }
    n as usize
}

fn as_u64(v: &Json, what: &str) -> u64 {
    let n = as_num(v, what);
    if n < 0.0 || n != n.trunc() || n > 9.0e15 {
        refuse("TRAIN-SPEC", &format!("train.json: '{what}' must be a non-negative integer, got {n}"));
    }
    n as u64
}

// ---------------- deterministic PRNG (SplitMix64 + Box-Muller) ----------------

struct Rng {
    state: u64,
    spare: Option<f64>,
}

impl Rng {
    fn new(seed: u64) -> Rng {
        Rng { state: seed, spare: None }
    }
    fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        z ^ (z >> 31)
    }
    fn uniform(&mut self) -> f64 {
        // [0, 1) with 53-bit resolution
        (self.next_u64() >> 11) as f64 / (1u64 << 53) as f64
    }
    fn normal(&mut self) -> f64 {
        if let Some(v) = self.spare.take() {
            return v;
        }
        let mut u1 = self.uniform();
        if u1 < 1e-300 {
            u1 = 1e-300;
        }
        let u2 = self.uniform();
        let r = (-2.0 * u1.ln()).sqrt();
        let t = 2.0 * std::f64::consts::PI * u2;
        self.spare = Some(r * t.sin());
        r * t.cos()
    }
}

// ---------------- linear algebra (f64, fixed order) ----------------

/// Eigendecomposition of a symmetric matrix by cyclic Jacobi rotation.
/// Deterministic: fixed sweep order, fixed tolerance, sign-normalised
/// eigenvectors (largest-|component| entry positive, first such on ties).
/// Returns (eigenvalues descending, eigenvector matrix columns-aligned:
/// vecs[i] is the eigenvector for vals[i], as a flat Vec of length n).
fn jacobi_eigen(a_in: &[f64], n: usize) -> (Vec<f64>, Vec<Vec<f64>>) {
    let mut a = a_in.to_vec();
    let mut v = vec![0.0f64; n * n];
    for i in 0..n {
        v[i * n + i] = 1.0;
    }
    for _sweep in 0..100 {
        let mut off = 0.0f64;
        for i in 0..n {
            for j in i + 1..n {
                off += a[i * n + j] * a[i * n + j];
            }
        }
        if off.sqrt() < 1e-13 {
            break;
        }
        for p in 0..n - 1 {
            for q in p + 1..n {
                let apq = a[p * n + q];
                if apq == 0.0 {
                    continue;
                }
                let app = a[p * n + p];
                let aqq = a[q * n + q];
                let tau = (aqq - app) / (2.0 * apq);
                let t = if tau >= 0.0 {
                    1.0 / (tau + (1.0 + tau * tau).sqrt())
                } else {
                    -1.0 / (-tau + (1.0 + tau * tau).sqrt())
                };
                let c = 1.0 / (1.0 + t * t).sqrt();
                let s = t * c;
                for k in 0..n {
                    let akp = a[k * n + p];
                    let akq = a[k * n + q];
                    a[k * n + p] = c * akp - s * akq;
                    a[k * n + q] = s * akp + c * akq;
                }
                for k in 0..n {
                    let apk = a[p * n + k];
                    let aqk = a[q * n + k];
                    a[p * n + k] = c * apk - s * aqk;
                    a[q * n + k] = s * apk + c * aqk;
                }
                for k in 0..n {
                    let vkp = v[k * n + p];
                    let vkq = v[k * n + q];
                    v[k * n + p] = c * vkp - s * vkq;
                    v[k * n + q] = s * vkp + c * vkq;
                }
            }
        }
    }
    let mut order: Vec<usize> = (0..n).collect();
    order.sort_by(|&i, &j| {
        a[j * n + j].partial_cmp(&a[i * n + i]).unwrap_or(std::cmp::Ordering::Equal)
            .then(i.cmp(&j))
    });
    let mut vals = Vec::with_capacity(n);
    let mut vecs = Vec::with_capacity(n);
    for &idx in &order {
        vals.push(a[idx * n + idx]);
        let mut col: Vec<f64> = (0..n).map(|row| v[row * n + idx]).collect();
        // sign normalisation
        let mut mi = 0usize;
        let mut mv = 0.0f64;
        for (i, &x) in col.iter().enumerate() {
            if x.abs() > mv {
                mv = x.abs();
                mi = i;
            }
        }
        if col[mi] < 0.0 {
            for x in col.iter_mut() {
                *x = -*x;
            }
        }
        vecs.push(col);
    }
    (vals, vecs)
}

/// features for one pose. DFA1: 3 features; DFA2/DFA3: 8 features.
fn features(class: &str, inputs: &[(f64, f64)], pose: &[f64]) -> Vec<f64> {
    let x1 = (pose[0] - inputs[0].0) / (inputs[0].1 - inputs[0].0);
    if class == "DFA1" {
        return vec![x1, (std::f64::consts::PI * x1).sin(), x1 * x1];
    }
    let x2 = (pose[1] - inputs[1].0) / (inputs[1].1 - inputs[1].0);
    let s1 = (std::f64::consts::PI * x1).sin();
    vec![x1, s1, x1 * x1, x2, (std::f64::consts::PI * x2).sin(), x2 * x2,
         x1 * x2, s1 * x2]
}

struct Mlp {
    w1: Vec<f64>, // d x h row-major
    b1: Vec<f64>,
    w2: Vec<f64>, // h x k row-major
    b2: Vec<f64>,
}

fn train_mlp(x: &[Vec<f64>], c: &[Vec<f64>], k: usize, hidden: usize,
             epochs: usize, seed: u64) -> Mlp {
    let n = x.len();
    let d = x[0].len();
    let mut rng = Rng::new(seed);
    let s1 = (2.0 / d as f64).sqrt();
    let mut w1: Vec<f64> = (0..d * hidden).map(|_| rng.normal() * s1).collect();
    let mut b1 = vec![0.0f64; hidden];
    let s2 = (2.0 / hidden as f64).sqrt();
    let mut w2: Vec<f64> = (0..hidden * k).map(|_| rng.normal() * s2).collect();
    let mut b2 = vec![0.0f64; k];
    let mut m1 = vec![0.0f64; d * hidden];
    let mut v1 = vec![0.0f64; d * hidden];
    let mut mb1 = vec![0.0f64; hidden];
    let mut vb1 = vec![0.0f64; hidden];
    let mut m2 = vec![0.0f64; hidden * k];
    let mut v2 = vec![0.0f64; hidden * k];
    let mut mb2 = vec![0.0f64; k];
    let mut vb2 = vec![0.0f64; k];
    let nf = n as f64;
    for t in 1..=epochs {
        // forward
        let mut h = vec![0.0f64; n * hidden];
        let mut y = vec![0.0f64; n * k];
        for i in 0..n {
            for j in 0..hidden {
                let mut acc = b1[j];
                for a in 0..d {
                    acc += x[i][a] * w1[a * hidden + j];
                }
                h[i * hidden + j] = acc.tanh();
            }
            for o in 0..k {
                let mut acc = b2[o];
                for j in 0..hidden {
                    acc += h[i * hidden + j] * w2[j * k + o];
                }
                y[i * k + o] = acc;
            }
        }
        // gradients (loss = mean over samples of sum of squared errors)
        let mut gw2 = vec![0.0f64; hidden * k];
        let mut gb2 = vec![0.0f64; k];
        let mut dh = vec![0.0f64; n * hidden];
        for i in 0..n {
            for o in 0..k {
                let e = 2.0 * (y[i * k + o] - c[i][o]) / nf;
                gb2[o] += e;
                for j in 0..hidden {
                    gw2[j * k + o] += h[i * hidden + j] * e;
                    dh[i * hidden + j] += e * w2[j * k + o];
                }
            }
        }
        let mut gw1 = vec![0.0f64; d * hidden];
        let mut gb1 = vec![0.0f64; hidden];
        for i in 0..n {
            for j in 0..hidden {
                let g = dh[i * hidden + j] * (1.0 - h[i * hidden + j] * h[i * hidden + j]);
                gb1[j] += g;
                for a in 0..d {
                    gw1[a * hidden + j] += x[i][a] * g;
                }
            }
        }
        let tf = t as f64;
        let bc1 = 1.0 - 0.9f64.powf(tf);
        let bc2 = 1.0 - 0.999f64.powf(tf);
        let adam = |p: &mut [f64], g: &[f64], m: &mut [f64], v: &mut [f64]| {
            for i in 0..p.len() {
                m[i] = 0.9 * m[i] + 0.1 * g[i];
                v[i] = 0.999 * v[i] + 0.001 * g[i] * g[i];
                let mh = m[i] / bc1;
                let vh = v[i] / bc2;
                p[i] -= 3e-3 * mh / (vh.sqrt() + 1e-8);
            }
        };
        adam(&mut w1, &gw1, &mut m1, &mut v1);
        adam(&mut b1, &gb1, &mut mb1, &mut vb1);
        adam(&mut w2, &gw2, &mut m2, &mut v2);
        adam(&mut b2, &gb2, &mut mb2, &mut vb2);
    }
    Mlp { w1, b1, w2, b2 }
}

fn mlp_forward(m: &Mlp, feats: &[f64], hidden: usize, k: usize) -> Vec<f64> {
    let d = feats.len();
    let mut h = vec![0.0f64; hidden];
    for j in 0..hidden {
        let mut acc = m.b1[j];
        for i in 0..d {
            acc += feats[i] * m.w1[i * hidden + j];
        }
        h[j] = acc.tanh();
    }
    let mut out = vec![0.0f64; k];
    for o in 0..k {
        let mut acc = m.b2[o];
        for j in 0..hidden {
            acc += h[j] * m.w2[j * k + o];
        }
        out[o] = acc;
    }
    out
}

// ---------------- package loading ----------------

struct Region {
    name: String,
    verts: usize,
    #[allow(dead_code)] // validated at load (count + duplicates); carried for the record
    indices: Vec<usize>,
    meta: Json,
}

struct Package {
    spec: Json,
    class: String,
    inputs: Vec<(String, f64, f64)>,
    envelope: Option<(f64, f64, f64, f64)>, // ext_knee, ext_slope, flex_knee, flex_slope
    regions: Vec<Region>,
    poses: Vec<Vec<f64>>,
    fields: Vec<Vec<Vec<f64>>>, // [region][sample][R*3]
    vposes: Vec<Vec<f64>>,
    vfields: Vec<Vec<Vec<f64>>>,
}

fn read_file_bytes(dir: &str, name: &str) -> Vec<u8> {
    let path = format!("{dir}/{name}");
    fs::read(&path).unwrap_or_else(|e| {
        refuse("TRAIN-FORMAT", &format!("cannot read package file {path}: {e}"))
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Loads a package data file whose sha256 is pinned in spec.files.sha256
/// under its file name (spec.files.<key> gives the name). Hash-verified;
/// size expectations are the caller's job (TRAIN-SHAPE there).
fn load_pinned_f64(dir: &str, spec: &Json, key: &str) -> (String, Vec<f64>) {
    let files = req(spec, "files");
    let name = as_str(req(files, key), key).to_string();
    let pins = req(files, "sha256");
    let pin = as_str(req(pins, &name), "sha256 pin").to_string();
    let bytes = read_file_bytes(dir, &name);
    let got = hex(&sha256::sha256(&bytes));
    if got != pin {
        refuse("TRAIN-HASH", &format!(
            "package file {name} sha256 {got} does not match spec pin {pin}; package refused"));
    }
    if bytes.len() % 8 != 0 {
        refuse("TRAIN-SHAPE", &format!(
            "package file {name} has {} bytes, not a multiple of 8", bytes.len()));
    }
    let vals: Vec<f64> = bytes.chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap()))
        .collect();
    (name, vals)
}

fn split_fields(flat: &[f64], regions: &[Region], n: usize, what: &str) -> Vec<Vec<Vec<f64>>> {
    let total: usize = regions.iter().map(|r| r.verts * 3).sum();
    if flat.len() != n * total {
        refuse("TRAIN-SHAPE", &format!(
            "{what} carries {} f64, layout expects {} ({} samples x {} region f64)",
            flat.len(), n * total, n, total));
    }
    let mut out = Vec::new();
    let mut off = 0usize;
    for r in regions {
        let w = r.verts * 3;
        let mut rows = Vec::with_capacity(n);
        for i in 0..n {
            rows.push(flat[off + i * w..off + (i + 1) * w].to_vec());
        }
        out.push(rows);
        off += n * w;
    }
    out
}

fn check_finite(vals: &[f64], what: &str) {
    for (i, v) in vals.iter().enumerate() {
        if !v.is_finite() {
            refuse("TRAIN-NONFINITE", &format!("{what}: non-finite value at flat index {i}"));
        }
    }
}

fn load_package(dir: &str) -> Package {
    let spec_text = {
        let b = read_file_bytes(dir, "train.json");
        String::from_utf8(b).unwrap_or_else(|_| {
            refuse("TRAIN-FORMAT", "train.json is not valid UTF-8")
        })
    };
    let spec = json_parse(&spec_text);
    let _ = as_obj(&spec, "root");
    let format = as_str(req(&spec, "format"), "format");
    if format != "deformer-approx/1" {
        refuse("TRAIN-SPEC", &format!("format '{format}' is not deformer-approx/1"));
    }
    let class = as_str(req(&spec, "class"), "class").to_string();
    let n_inputs_expect = match class.as_str() {
        "DFA1" => 1,
        "DFA2" | "DFA3" | "DFA4" => 0, // DFA4: 1 or 2; checked below
        other => refuse("TRAIN-SPEC", &format!("unknown class '{other}'")),
    };
    let inputs: Vec<(String, f64, f64)> = as_arr(req(&spec, "inputs"), "inputs")
        .iter()
        .map(|iv| {
            let name = as_str(req(iv, "name"), "inputs[].name").to_string();
            let min = as_num(req(iv, "min"), "inputs[].min");
            let max = as_num(req(iv, "max"), "inputs[].max");
            if !(min < max) {
                refuse("TRAIN-SPEC", &format!("input '{name}': min {min} must be < max {max}"));
            }
            (name, min, max)
        })
        .collect();
    if n_inputs_expect > 0 && inputs.len() != n_inputs_expect {
        refuse("TRAIN-SPEC", &format!(
            "class {class} expects {n_inputs_expect} inputs, spec declares {}", inputs.len()));
    }
    if class == "DFA4" && inputs.len() != 1 && inputs.len() != 2 {
        refuse("TRAIN-SPEC", "class DFA4 expects 1 or 2 inputs");
    }
    let envelope = if class == "DFA2" {
        let e = req(&spec, "envelope");
        Some((
            as_num(req(e, "ext_knee"), "envelope.ext_knee"),
            as_num(req(e, "ext_slope"), "envelope.ext_slope"),
            as_num(req(e, "flex_knee"), "envelope.flex_knee"),
            as_num(req(e, "flex_slope"), "envelope.flex_slope"),
        ))
    } else {
        None
    };
    let mut regions = Vec::new();
    for rv in as_arr(req(&spec, "regions"), "regions") {
        let name = as_str(req(rv, "name"), "regions[].name").to_string();
        let verts = as_usize(req(rv, "verts"), "regions[].verts");
        if verts == 0 {
            refuse("TRAIN-SPEC", &format!("region '{name}': verts must be > 0"));
        }
        let idx: Vec<usize> = as_arr(req(rv, "vertex_indices"), "regions[].vertex_indices")
            .iter()
            .map(|v| as_usize(v, "regions[].vertex_indices[]"))
            .collect();
        if idx.len() != verts {
            refuse("TRAIN-SHAPE", &format!(
                "region '{name}': vertex_indices has {} entries, verts declares {verts}",
                idx.len()));
        }
        let mut sorted = idx.clone();
        sorted.sort_unstable();
        for w in sorted.windows(2) {
            if w[0] == w[1] {
                refuse("TRAIN-SHAPE", &format!(
                    "region '{name}': duplicate vertex index {}", w[0]));
            }
        }
        regions.push(Region { name, verts, indices: idx, meta: rv.clone() });
    }
    if regions.is_empty() {
        refuse("TRAIN-SPEC", "spec declares no regions");
    }
    let ni = inputs.len();
    let total_region: usize = regions.iter().map(|r| r.verts * 3).sum();
    // poses first (counts are needed to size the field files)
    let files = req(&spec, "files");
    let poses_name = as_str(req(files, "poses"), "files.poses").to_string();
    let pin = as_str(req(req(files, "sha256"), &poses_name), "pin").to_string();
    let pbytes = read_file_bytes(dir, &poses_name);
    if hex(&sha256::sha256(&pbytes)) != pin {
        refuse("TRAIN-HASH", &format!("package file {poses_name} sha256 does not match spec pin"));
    }
    if pbytes.len() % (8 * ni) != 0 {
        refuse("TRAIN-SHAPE", &format!(
            "poses file {poses_name} has {} bytes, not a multiple of {} inputs x 8",
            pbytes.len(), ni));
    }
    let n = pbytes.len() / (8 * ni);
    if n == 0 {
        refuse("TRAIN-EMPTY", "package carries zero training samples");
    }
    let pflat: Vec<f64> = pbytes.chunks_exact(8)
        .map(|c| f64::from_le_bytes(c.try_into().unwrap())).collect();
    check_finite(&pflat, "poses");
    let poses: Vec<Vec<f64>> = (0..n).map(|i| pflat[i * ni..(i + 1) * ni].to_vec()).collect();

    let _ = total_region;
    let (_, sflat) = load_pinned_f64(dir, &spec, "samples");
    check_finite(&sflat, "samples");
    let fields = split_fields(&sflat, &regions, n, "samples");
    let (_, vpflat) = load_pinned_f64(dir, &spec, "validation_poses");
    check_finite(&vpflat, "validation_poses");
    if vpflat.len() % ni != 0 {
        refuse("TRAIN-SHAPE", &format!(
            "validation_poses carries {} f64, not a multiple of {} inputs",
            vpflat.len(), ni));
    }
    let nv = vpflat.len() / ni;
    if nv == 0 {
        refuse("TRAIN-EMPTY", "package carries zero validation samples");
    }
    let vposes: Vec<Vec<f64>> = (0..nv)
        .map(|i| vpflat[i * ni..(i + 1) * ni].to_vec()).collect();
    let (_, vsflat) = load_pinned_f64(dir, &spec, "validation_samples");
    check_finite(&vsflat, "validation_samples");
    let vfields = split_fields(&vsflat, &regions, nv, "validation_samples");

    // pose-range validation (train + validation), envelope for DFA2
    let check_poses = |ps: &[Vec<f64>], what: &str| {
        for (pi, pose) in ps.iter().enumerate() {
            for (ii, &(ref nm, mn, mx)) in inputs.iter().enumerate() {
                let v = pose[ii];
                if !(mn..=mx).contains(&v) {
                    refuse("TRAIN-RANGE", &format!(
                        "{what} pose {pi}: input '{nm}' value {v} outside declared range [{mn}, {mx}]"));
                }
            }
            if let Some((ek, es, fk, fs_)) = envelope {
                let (th, ph) = (pose[0], pose[1]);
                let mut lim = inputs[0].2;
                if ph < -ek {
                    lim -= es * (-ph - ek);
                }
                if ph > fk {
                    lim -= fs_ * (ph - fk);
                }
                if th > lim + 1e-9 {
                    refuse("TRAIN-RANGE", &format!(
                        "{what} pose {pi}: ({th}, {ph}) exceeds the coupled envelope limit {lim:.4}"));
                }
            }
        }
    };
    check_poses(&poses, "training");
    check_poses(&vposes, "validation");

    // teacher sanity: every region's field must actually move somewhere
    for (ri, r) in regions.iter().enumerate() {
        let mut mx = 0.0f64;
        for row in &fields[ri] {
            for &v in row {
                mx = mx.max(v.abs());
            }
        }
        if mx == 0.0 {
            refuse("TRAIN-DEGENERATE", &format!(
                "region '{}': training field is identically zero (teacher sanity fails)", r.name));
        }
    }

    Package {
        spec, class, inputs: inputs.into_iter().map(|(nm, a, b)| (nm, a, b)).collect(),
        envelope, regions, poses, fields, vposes, vfields,
    }
}

// ---------------- fitting ----------------

struct RegionFit {
    k: usize,
    basis: Vec<Vec<f64>>, // k morphs, each R*3
    cmean: Vec<f64>,
    cstd: Vec<f64>,
    mlp: Mlp,
    ladder: Vec<(usize, f64, f64, f64, bool)>, // k, max_m, rms_m, teacher_max_m, passed
}

fn eval_region(
    class: &str,
    ranges: &[(f64, f64)],
    basis: &[Vec<f64>],
    mlp: &Mlp,
    cmean: &[f64],
    cstd: &[f64],
    hidden: usize,
    vposes: &[Vec<f64>],
    vfields: &[Vec<f64>],
) -> (f64, f64, f64) {
    let k = basis.len();
    let mut max_err = 0.0f64;
    let mut sumsq = 0.0f64;
    let mut count = 0usize;
    let mut teacher_max = 0.0f64;
    for (pi, pose) in vposes.iter().enumerate() {
        let feats = features(class, ranges, pose);
        let raw = mlp_forward(mlp, &feats, hidden, k);
        let coeff: Vec<f64> = (0..k).map(|j| raw[j] * cstd[j] + cmean[j]).collect();
        let truth = &vfields[pi];
        let r3 = truth.len();
        let mut approx = vec![0.0f64; r3];
        for j in 0..k {
            for v in 0..r3 {
                approx[v] += coeff[j] * basis[j][v];
            }
        }
        for vtx in 0..r3 / 3 {
            let dx = approx[vtx * 3] - truth[vtx * 3];
            let dy = approx[vtx * 3 + 1] - truth[vtx * 3 + 1];
            let dz = approx[vtx * 3 + 2] - truth[vtx * 3 + 2];
            let e = (dx * dx + dy * dy + dz * dz).sqrt();
            let t = (truth[vtx * 3] * truth[vtx * 3]
                + truth[vtx * 3 + 1] * truth[vtx * 3 + 1]
                + truth[vtx * 3 + 2] * truth[vtx * 3 + 2]).sqrt();
            if e > max_err {
                max_err = e;
            }
            if t > teacher_max {
                teacher_max = t;
            }
            sumsq += e * e;
            count += 1;
        }
    }
    (max_err, (sumsq / count as f64).sqrt(), teacher_max)
}

/// Gram-side basis recovery: eigendecompose G = D D^T (n x n) instead
/// of the covariance C = D^T D (r3 x r3). Mathematically the same
/// decomposition: for an eigenpair (lambda, u) of G with lambda > 0,
/// v = D^T u / sqrt(lambda) is the corresponding unit right singular
/// vector of D, with the same eigenvalue lambda = sigma^2. The cost
/// follows the SAMPLE count cubed (Jacobi on n) instead of the region
/// dimension cubed. Sign normalisation matches jacobi_eigen's law
/// (largest-|component| entry positive, first such on ties), applied
/// to the recovered v. Deterministic: fixed-order products throughout.
fn gram_basis(rows: &[Vec<f64>], n: usize, r3: usize, kmax: usize, region: &str) -> Vec<Vec<f64>> {
    let mut g = vec![0.0f64; n * n];
    for i in 0..n {
        for j in i..n {
            let mut acc = 0.0f64;
            for t in 0..r3 {
                acc += rows[i][t] * rows[j][t];
            }
            g[i * n + j] = acc;
        }
    }
    for i in 0..n {
        for j in i + 1..n {
            g[j * n + i] = g[i * n + j];
        }
    }
    let (vals, uvecs) = jacobi_eigen(&g, n);
    let lmax = vals[0];
    if !(lmax > 0.0) {
        refuse("TRAIN-DEGENERATE", &format!(
            "region '{region}': gram path finds no positive eigenvalue (field carries no energy)"));
    }
    let tol = lmax * 1e-12;
    let mut basis: Vec<Vec<f64>> = Vec::with_capacity(kmax);
    for j in 0..kmax {
        let lam = vals[j];
        if lam <= tol {
            break;
        }
        let inv = 1.0 / lam.sqrt();
        let u = &uvecs[j];
        let mut v = vec![0.0f64; r3];
        for i in 0..n {
            let c = u[i] * inv;
            if c == 0.0 {
                continue;
            }
            for t in 0..r3 {
                v[t] += c * rows[i][t];
            }
        }
        sign_normalise(&mut v);
        basis.push(v);
    }
    // Zero-energy completion. The analytic teacher fields are
    // low-rank (maren/alma region A: rank 4 at f64 precision against
    // a ladder kmax of 16): beyond the rank, lambda ~ 0 and
    // D^T u / sqrt(lambda) is undefined -- there is no singular
    // vector to recover, because the field has no component there.
    // The covariance path papers over this with Jacobi's arbitrary
    // null-space vectors; the Gram path completes deterministically
    // instead: canonical axes in fixed order, Gram-Schmidt against
    // the recovered basis (two passes, fp hygiene), keeping the
    // first candidates that survive. Coefficients on the completed
    // components are zero to fp precision (they are orthogonal to
    // the field's row space), exactly as on the covariance path.
    if basis.len() < kmax {
        let mut cand = 0usize;
        while basis.len() < kmax {
            if cand >= r3 {
                refuse("TRAIN-SPEC", &format!(
                    "region '{region}': cannot complete gram basis to k={kmax} in dimension {r3}"));
            }
            let mut v = vec![0.0f64; r3];
            v[cand] = 1.0;
            cand += 1;
            for _ in 0..2 {
                for b in &basis {
                    let d: f64 = v.iter().zip(b.iter()).map(|(x, y)| x * y).sum();
                    for t in 0..r3 {
                        v[t] -= d * b[t];
                    }
                }
            }
            let norm = v.iter().map(|x| x * x).sum::<f64>().sqrt();
            if norm < 0.5 {
                continue;
            }
            for x in v.iter_mut() {
                *x /= norm;
            }
            sign_normalise(&mut v);
            basis.push(v);
        }
    }
    basis
}

/// Sign normalisation, the jacobi_eigen law: the largest-|component|
/// entry (first such on ties) is made positive.
fn sign_normalise(v: &mut [f64]) {
    let mut mi = 0usize;
    let mut mv = 0.0f64;
    for (i, &x) in v.iter().enumerate() {
        if x.abs() > mv {
            mv = x.abs();
            mi = i;
        }
    }
    if v[mi] < 0.0 {
        for x in v.iter_mut() {
            *x = -*x;
        }
    }
}

fn fit_region_mlp(
    pkg: &Package,
    ri: usize,
    ranges: &[(f64, f64)],
    ladder: &[usize],
    hidden: usize,
    epochs: usize,
    seed: u64,
    anchor_copies: usize,
    rest_pose: &[f64],
    gate: (f64, f64, f64),
    ladder_full: bool,
    gram: bool,
) -> (Option<RegionFit>, Vec<(usize, f64, f64, f64, bool)>) {
    let rows = &pkg.fields[ri];
    let n = rows.len();
    let r3 = rows[0].len();
    let kmax = *ladder.iter().max().unwrap();
    let basis_all: Vec<Vec<f64>> = if gram {
        if kmax > n {
            refuse("TRAIN-SPEC", &format!(
                "ladder k={kmax} exceeds sample count {n} (gram path)"));
        }
        gram_basis(rows, n, r3, kmax, &pkg.regions[ri].name)
    } else {
        // covariance C = D^T D (r3 x r3)
        let mut cov = vec![0.0f64; r3 * r3];
        for row in rows {
            for i in 0..r3 {
                let ri_v = row[i];
                if ri_v == 0.0 {
                    continue;
                }
                for j in i..r3 {
                    cov[i * r3 + j] += ri_v * row[j];
                }
            }
        }
        for i in 0..r3 {
            for j in i + 1..r3 {
                cov[j * r3 + i] = cov[i * r3 + j];
            }
        }
        let (_vals, vecs) = jacobi_eigen(&cov, r3);
        if kmax > vecs.len() {
            refuse("TRAIN-SPEC", &format!(
                "ladder k={kmax} exceeds region dimension {}", vecs.len()));
        }
        vecs[..kmax].to_vec()
    };
    // coefficients for the full kmax basis: C = D @ basis^T
    let coeff_all: Vec<Vec<f64>> = rows
        .iter()
        .map(|row| {
            basis_all
                .iter()
                .map(|b| row.iter().zip(b.iter()).map(|(a, b)| a * b).sum())
                .collect()
        })
        .collect();
    let x_all: Vec<Vec<f64>> = pkg
        .poses
        .iter()
        .map(|p| features(&pkg.class, ranges, p))
        .collect();
    let rest_feats = features(&pkg.class, ranges, rest_pose);
    let mut ladder_results = Vec::new();
    let mut chosen: Option<RegionFit> = None;
    for &k in ladder {
        let basis: Vec<Vec<f64>> = basis_all[..k].to_vec();
        let mut cmean = vec![0.0f64; k];
        for c in &coeff_all {
            for j in 0..k {
                cmean[j] += c[j];
            }
        }
        for j in 0..k {
            cmean[j] /= n as f64;
        }
        let mut cstd = vec![0.0f64; k];
        for c in &coeff_all {
            for j in 0..k {
                cstd[j] += (c[j] - cmean[j]) * (c[j] - cmean[j]);
            }
        }
        for j in 0..k {
            cstd[j] = (cstd[j] / n as f64).sqrt() + 1e-12;
        }
        // standardised targets + rest-anchor augmentation
        let mut xs: Vec<Vec<f64>> = x_all.clone();
        let mut cs: Vec<Vec<f64>> = coeff_all
            .iter()
            .map(|c| (0..k).map(|j| (c[j] - cmean[j]) / cstd[j]).collect())
            .collect();
        let anchor_target: Vec<f64> = (0..k).map(|j| -cmean[j] / cstd[j]).collect();
        for _ in 0..anchor_copies {
            xs.push(rest_feats.clone());
            cs.push(anchor_target.clone());
        }
        let mlp = train_mlp(&xs, &cs, k, hidden, epochs, seed);
        let (mx, rms, tmax) = eval_region(
            &pkg.class, ranges, &basis, &mlp, &cmean, &cstd, hidden,
            &pkg.vposes, &pkg.vfields[ri],
        );
        let passed = mx <= gate.0 && rms <= gate.1 && mx <= gate.2 * tmax;
        ladder_results.push((k, mx, rms, tmax, passed));
        println!(
            "  region {} k={}: validation max {:.3} mm, rms {:.3} mm, rel {:.2}% -> {}",
            pkg.regions[ri].name,
            k,
            mx * 1000.0,
            rms * 1000.0,
            100.0 * mx / tmax,
            if passed { "PASS" } else { "fail" }
        );
        if passed {
            chosen = Some(RegionFit { k, basis, cmean, cstd, mlp, ladder: ladder_results.clone() });
            if !ladder_full {
                break;
            }
        }
    }
    if let Some(mut f) = chosen {
        f.ladder = ladder_results.clone();
        (Some(f), ladder_results)
    } else {
        (None, ladder_results)
    }
}

// ---------------- emission ----------------

fn push_u32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_f64(buf: &mut Vec<u8>, v: f64) {
    buf.extend_from_slice(&v.to_le_bytes());
}

fn push_f64s(buf: &mut Vec<u8>, vs: &[f64]) {
    for v in vs {
        push_f64(buf, *v);
    }
}

fn write_out(path: &str, bytes: &[u8]) {
    fs::write(path, bytes).unwrap_or_else(|e| {
        refuse("TRAIN-IO", &format!("cannot write {path}: {e}"))
    });
}

fn f64le_bytes(vals: &[f64]) -> Vec<u8> {
    let mut b = Vec::with_capacity(vals.len() * 8);
    for v in vals {
        b.extend_from_slice(&v.to_le_bytes());
    }
    b
}

fn num(v: f64) -> Json {
    Json::Num(v)
}

fn ladder_json(ladder: &[(usize, f64, f64, f64, bool)]) -> Json {
    let mut pairs = Vec::new();
    for (k, mx, rms, tmax, passed) in ladder {
        pairs.push((
            k.to_string(),
            Json::Obj(vec![
                ("max_m".into(), num(*mx)),
                ("passed".into(), Json::Bool(*passed)),
                ("rms_m".into(), num(*rms)),
                ("teacher_max_m".into(), num(*tmax)),
            ]),
        ));
    }
    Json::Obj(pairs)
}

// ---------------- main ----------------

fn main() {
    let args: Vec<String> = env::args().collect();
    if args.len() != 3 {
        eprintln!("usage: deform-train <package-dir> <out-dir>");
        exit(64);
    }
    let (pkg_dir, out_dir) = (args[1].clone(), args[2].clone());
    let pkg = load_package(&pkg_dir);
    let spec = &pkg.spec;
    // seed is required for the MLP classes (it drives weight init);
    // DFA4 freezes an exemplar set verbatim and has no use for one.
    let seed = if pkg.class == "DFA4" {
        0
    } else {
        as_u64(req(spec, "seed"), "seed")
    };
    let gate_j = req(spec, "gate");
    let gate = (
        as_num(req(gate_j, "max_m"), "gate.max_m"),
        as_num(req(gate_j, "rms_m"), "gate.rms_m"),
        as_num(req(gate_j, "rel"), "gate.rel"),
    );
    let ranges: Vec<(f64, f64)> = pkg.inputs.iter().map(|(_, a, b)| (*a, *b)).collect();
    fs::create_dir_all(&out_dir).unwrap_or_else(|e| {
        refuse("TRAIN-IO", &format!("cannot create out dir {out_dir}: {e}"))
    });

    let mut manifest_pairs: Vec<(String, Json)> = Vec::new();
    let set = |pairs: &mut Vec<(String, Json)>, k: &str, v: Json| {
        pairs.retain(|(ek, _)| ek != k);
        pairs.push((k.to_string(), v));
    };
    set(&mut manifest_pairs, "format", Json::Str("deformer-approx/1".into()));
    for key in ["tranche", "character", "mesh", "teacher", "physiology"] {
        if let Some(v) = obj_get(spec, key) {
            set(&mut manifest_pairs, key, v.clone());
        }
    }
    if let Some(extra) = obj_get(spec, "extra_manifest") {
        for (k, v) in as_obj(extra, "extra_manifest").clone() {
            set(&mut manifest_pairs, &k, v);
        }
    }
    let inputs_json: Vec<Json> = pkg
        .inputs
        .iter()
        .map(|(nm, a, b)| {
            Json::Obj(vec![
                ("name".into(), Json::Str(nm.clone())),
                ("range".into(), Json::Arr(vec![num(*a), num(*b)])),
            ])
        })
        .collect();
    set(&mut manifest_pairs, "inputs", Json::Arr(inputs_json));
    if let Some(e) = obj_get(spec, "envelope") {
        set(&mut manifest_pairs, "envelope", e.clone());
    }
    set(&mut manifest_pairs, "gate", Json::Obj(vec![
        ("max_m".into(), num(gate.0)),
        ("rel".into(), num(gate.2)),
        ("rms_m".into(), num(gate.1)),
        ("validation_samples".into(), num(pkg.vposes.len() as f64)),
    ]));

    let mut region_metas: Vec<Json> = Vec::new();
    let mut ladder_map: Vec<(String, Json)> = Vec::new();
    let basis_bytes: Vec<u8>;
    let model_bytes: Vec<u8>;
    let model_kind: &str;

    if pkg.class == "DFA4" {
        model_kind = "exemplar retrieval (nearest neighbour over frozen exemplars, weighted normalised pose distance, lowest-index tie-break)";
        // duplicate-pose refusal
        let ni = pkg.inputs.len();
        let scales: Vec<f64> = match obj_get(spec, "dist_scales") {
            Some(s) => as_arr(s, "dist_scales").iter().map(|v| as_num(v, "dist_scales[]")).collect(),
            None => ranges.iter().map(|(a, b)| 1.0 / (b - a)).collect(),
        };
        if scales.len() != ni {
            refuse("TRAIN-SPEC", "dist_scales length does not match input count");
        }
        for a in 0..pkg.poses.len() {
            for b in a + 1..pkg.poses.len() {
                let mut d = 0.0f64;
                for i in 0..ni {
                    let diff = (pkg.poses[a][i] - pkg.poses[b][i]) * scales[i];
                    d += diff * diff;
                }
                if d < 1e-24 {
                    refuse("TRAIN-DUPPOSE", &format!(
                        "exemplar poses {a} and {b} coincide (normalised distance {:.3e})", d.sqrt()));
                }
            }
        }
        if pkg.poses.len() < 2 {
            refuse("TRAIN-DEGENERATE", "exemplar set carries fewer than 2 exemplars");
        }
        // validation metrics: NN retrieval over the training exemplars
        let mut max_err = 0.0f64;
        let mut sumsq = 0.0f64;
        let mut count = 0usize;
        let mut teacher_max = 0.0f64;
        for (vi, vp) in pkg.vposes.iter().enumerate() {
            let mut best = 0usize;
            let mut best_d = f64::INFINITY;
            for (e, ep) in pkg.poses.iter().enumerate() {
                let mut d = 0.0f64;
                for i in 0..ni {
                    let diff = (vp[i] - ep[i]) * scales[i];
                    d += diff * diff;
                }
                if d < best_d {
                    best_d = d;
                    best = e;
                }
            }
            for (ri, r) in pkg.regions.iter().enumerate() {
                let truth = &pkg.vfields[ri][vi];
                let approx = &pkg.fields[ri][best];
                for vtx in 0..r.verts {
                    let dx = approx[vtx * 3] - truth[vtx * 3];
                    let dy = approx[vtx * 3 + 1] - truth[vtx * 3 + 1];
                    let dz = approx[vtx * 3 + 2] - truth[vtx * 3 + 2];
                    let e = (dx * dx + dy * dy + dz * dz).sqrt();
                    let t = (truth[vtx * 3] * truth[vtx * 3]
                        + truth[vtx * 3 + 1] * truth[vtx * 3 + 1]
                        + truth[vtx * 3 + 2] * truth[vtx * 3 + 2]).sqrt();
                    if e > max_err {
                        max_err = e;
                    }
                    if t > teacher_max {
                        teacher_max = t;
                    }
                    sumsq += e * e;
                    count += 1;
                }
            }
        }
        let rms = (sumsq / count as f64).sqrt();
        let passed = max_err <= gate.0 && rms <= gate.1 && max_err <= gate.2 * teacher_max;
        println!(
            "  DFA4 retrieval: validation max {:.3} mm, rms {:.3} mm, rel {:.2}% -> {}",
            max_err * 1000.0, rms * 1000.0, 100.0 * max_err / teacher_max,
            if passed { "PASS" } else { "fail" });
        ladder_map.push(("retrieval".into(), Json::Obj(vec![
            ("max_m".into(), num(max_err)),
            ("passed".into(), Json::Bool(passed)),
            ("rms_m".into(), num(rms)),
            ("teacher_max_m".into(), num(teacher_max)),
        ])));
        if !passed {
            let mut s = String::new();
            json_write(&Json::Obj(ladder_map.clone()), 0, &mut s);
            write_out(&format!("{out_dir}/ladder-results.json"), s.as_bytes());
            refuse("TRAIN-GATE",
                   "exemplar retrieval fails the validation gate; artefact not frozen");
        }
        // basis.f64le: exemplar-major fields
        let mut blob: Vec<f64> = Vec::new();
        for e in 0..pkg.poses.len() {
            for ri in 0..pkg.regions.len() {
                blob.extend_from_slice(&pkg.fields[ri][e]);
            }
        }
        basis_bytes = f64le_bytes(&blob);
        let basis_sha = sha256::sha256(&basis_bytes);
        let mut mb: Vec<u8> = Vec::new();
        mb.extend_from_slice(b"DFA4");
        push_u32(&mut mb, 4);
        push_u32(&mut mb, ni as u32);
        for i in 0..ni {
            push_f64(&mut mb, ranges[i].0);
            push_f64(&mut mb, ranges[i].1);
            push_f64(&mut mb, scales[i]);
        }
        push_u32(&mut mb, pkg.poses.len() as u32);
        push_u32(&mut mb, pkg.regions.len() as u32);
        for r in &pkg.regions {
            push_u32(&mut mb, r.verts as u32);
        }
        for p in &pkg.poses {
            push_f64s(&mut mb, p);
        }
        mb.extend_from_slice(&basis_sha);
        model_bytes = mb;
        for r in &pkg.regions {
            region_metas.push(r.meta.clone());
        }
        set(&mut manifest_pairs, "model", Json::Obj(vec![
            ("basis_layout".into(), Json::Str(
                "exemplar-major: for each exemplar, per-region R x 3 float64 LE fields concatenated in region order, metres, bind frame".into())),
            ("basis_sha256".into(), Json::Str(hex(&sha256::sha256(&basis_bytes)))),
            ("exemplars".into(), num(pkg.poses.len() as f64)),
            ("kind".into(), Json::Str(model_kind.into())),
            ("model_bin_sha256".into(), Json::Str(hex(&sha256::sha256(&model_bytes)))),
            ("payload".into(), Json::Str("DFA4".into())),
        ]));
    } else {
        // MLP classes DFA1 / DFA2 / DFA3
        model_kind = match pkg.class.as_str() {
            "DFA1" => "svd-basis + mlp(tanh) pose->weights",
            "DFA2" => "per-region svd-basis + mlp(tanh) pose->weights (NMM-Local analogue)",
            _ => "per-region svd-basis + mlp(tanh) (pose, contact phase)->weights",
        };
        let epochs = as_usize(req(spec, "epochs"), "epochs");
        let hidden = as_usize(req(spec, "hidden"), "hidden");
        if epochs == 0 || hidden == 0 {
            refuse("TRAIN-SPEC", "epochs and hidden must be > 0");
        }
        let ladder: Vec<usize> = as_arr(req(spec, "ladder"), "ladder")
            .iter()
            .map(|v| as_usize(v, "ladder[]"))
            .collect();
        if ladder.is_empty() || ladder.iter().any(|&k| k == 0) {
            refuse("TRAIN-SPEC", "ladder must be a non-empty list of positive k values");
        }
        // rest_anchor_copies and rest_pose are REQUIRED for the MLP
        // classes: the anchor is load-bearing for the rest-pose gate,
        // and a silent default here once trained a whole fleet
        // unanchored (T5 first run, caught by the harness's C4).
        let anchor_copies = match obj_get(spec, "rest_anchor_copies") {
            Some(v) => as_usize(v, "rest_anchor_copies"),
            None => refuse("TRAIN-FORMAT",
                           "train.json: missing required field 'rest_anchor_copies'"),
        };
        let rest_pose: Vec<f64> = match obj_get(spec, "rest_pose") {
            Some(v) => as_arr(v, "rest_pose").iter().map(|x| as_num(x, "rest_pose[]")).collect(),
            None => refuse("TRAIN-FORMAT",
                           "train.json: missing required field 'rest_pose'"),
        };
        if rest_pose.len() != pkg.inputs.len() {
            refuse("TRAIN-SPEC", "rest_pose length does not match input count");
        }
        let ladder_full = matches!(obj_get(spec, "ladder_full"), Some(Json::Bool(true)));
        // svd_path is optional and defaults to the incumbent covariance
        // path; "gram" selects the Gram-side eigensolver (sample-count
        // cost) for oversized regions. Unknown values refuse by name.
        let gram = match obj_get(spec, "svd_path") {
            None => false,
            Some(Json::Str(s)) if s == "covariance" => false,
            Some(Json::Str(s)) if s == "gram" => true,
            Some(Json::Str(s)) => refuse("TRAIN-SPEC", &format!(
                "svd_path '{s}' is not a known path (covariance|gram)")),
            Some(_) => refuse("TRAIN-SPEC", "svd_path must be a string (covariance|gram)"),
        };
        let mut fits: Vec<RegionFit> = Vec::new();
        let mut any_fail = false;
        for ri in 0..pkg.regions.len() {
            let (fit, ladder_res) = fit_region_mlp(
                &pkg, ri, &ranges, &ladder, hidden, epochs, seed,
                anchor_copies, &rest_pose, gate, ladder_full, gram,
            );
            ladder_map.push((pkg.regions[ri].name.clone(), ladder_json(&ladder_res)));
            match fit {
                Some(f) => fits.push(f),
                None => {
                    any_fail = true;
                }
            }
        }
        if any_fail {
            let mut s = String::new();
            json_write(&Json::Obj(ladder_map.clone()), 0, &mut s);
            write_out(&format!("{out_dir}/ladder-results.json"), s.as_bytes());
            refuse("TRAIN-GATE",
                   "at least one region has no passing ladder entry; artefact not frozen (ladder-results.json written)");
        }
        // basis blob: per-region k x R x 3 blocks in region order
        let mut blob: Vec<f64> = Vec::new();
        let mut region_basis_sha: Vec<String> = Vec::new();
        for f in &fits {
            let start = blob.len();
            for morph in &f.basis {
                blob.extend_from_slice(morph);
            }
            let block = f64le_bytes(&blob[start..]);
            region_basis_sha.push(hex(&sha256::sha256(&block)));
        }
        basis_bytes = f64le_bytes(&blob);
        let basis_sha = sha256::sha256(&basis_bytes);
        let mut mb: Vec<u8> = Vec::new();
        match pkg.class.as_str() {
            "DFA1" => {
                let f = &fits[0];
                mb.extend_from_slice(b"DFA1");
                push_u32(&mut mb, 1);
                push_u32(&mut mb, pkg.regions[0].verts as u32);
                push_u32(&mut mb, f.k as u32);
                push_u32(&mut mb, hidden as u32);
                push_f64(&mut mb, ranges[0].0);
                push_f64(&mut mb, ranges[0].1);
                push_f64s(&mut mb, &f.cmean);
                push_f64s(&mut mb, &f.cstd);
                push_f64s(&mut mb, &f.mlp.w1);
                push_f64s(&mut mb, &f.mlp.b1);
                push_f64s(&mut mb, &f.mlp.w2);
                push_f64s(&mut mb, &f.mlp.b2);
            }
            "DFA2" => {
                let (ek, es, fk, fs_) = pkg.envelope.unwrap();
                mb.extend_from_slice(b"DFA2");
                push_u32(&mut mb, 2);
                push_u32(&mut mb, 2);
                push_f64(&mut mb, ranges[0].0);
                push_f64(&mut mb, ranges[0].1);
                push_f64(&mut mb, ranges[1].0);
                push_f64(&mut mb, ranges[1].1);
                push_f64(&mut mb, ek);
                push_f64(&mut mb, es);
                push_f64(&mut mb, fk);
                push_f64(&mut mb, fs_);
                push_u32(&mut mb, 8);
                push_u32(&mut mb, hidden as u32);
                push_u32(&mut mb, fits.len() as u32);
                for (ri, f) in fits.iter().enumerate() {
                    push_u32(&mut mb, pkg.regions[ri].verts as u32);
                    push_u32(&mut mb, f.k as u32);
                    push_f64s(&mut mb, &f.cmean);
                    push_f64s(&mut mb, &f.cstd);
                    push_f64s(&mut mb, &f.mlp.w1);
                    push_f64s(&mut mb, &f.mlp.b1);
                    push_f64s(&mut mb, &f.mlp.w2);
                    push_f64s(&mut mb, &f.mlp.b2);
                }
            }
            _ => {
                // DFA3
                mb.extend_from_slice(b"DFA3");
                push_u32(&mut mb, 3);
                push_u32(&mut mb, 2);
                push_f64(&mut mb, ranges[0].0);
                push_f64(&mut mb, ranges[0].1);
                push_f64(&mut mb, ranges[1].0);
                push_f64(&mut mb, ranges[1].1);
                push_u32(&mut mb, 8);
                push_u32(&mut mb, hidden as u32);
                push_u32(&mut mb, fits.len() as u32);
                for (ri, f) in fits.iter().enumerate() {
                    push_u32(&mut mb, pkg.regions[ri].verts as u32);
                    push_u32(&mut mb, f.k as u32);
                    push_f64s(&mut mb, &f.cmean);
                    push_f64s(&mut mb, &f.cstd);
                    push_f64s(&mut mb, &f.mlp.w1);
                    push_f64s(&mut mb, &f.mlp.b1);
                    push_f64s(&mut mb, &f.mlp.w2);
                    push_f64s(&mut mb, &f.mlp.b2);
                }
            }
        }
        mb.extend_from_slice(&basis_sha);
        model_bytes = mb;
        for (ri, r) in pkg.regions.iter().enumerate() {
            let mut pairs = as_obj(&r.meta, "region").clone();
            pairs.retain(|(k, _)| k != "basis_count" && k != "basis_sha256");
            pairs.push(("basis_count".into(), num(fits[ri].k as f64)));
            pairs.push(("basis_sha256".into(), Json::Str(region_basis_sha[ri].clone())));
            region_metas.push(Json::Obj(pairs));
        }
        set(&mut manifest_pairs, "model", Json::Obj(vec![
            ("basis_layout".into(), Json::Str(
                "per-region k x R x 3 float64 LE blocks concatenated in region order, metres, bind frame".into())),
            ("basis_sha256".into(), Json::Str(hex(&sha256::sha256(&basis_bytes)))),
            ("hidden".into(), num(hidden as f64)),
            ("kind".into(), Json::Str(model_kind.into())),
            ("model_bin_sha256".into(), Json::Str(hex(&sha256::sha256(&model_bytes)))),
            ("payload".into(), Json::Str(pkg.class.clone())),
        ]));
        let mut training_pairs: Vec<(String, Json)> = vec![
            ("epochs".into(), num(epochs as f64)),
            ("ladder".into(), Json::Arr(ladder.iter().map(|k| num(*k as f64)).collect())),
            ("ladder_results".into(), Json::Obj(ladder_map.clone())),
            ("rest_anchor_copies".into(), num(anchor_copies as f64)),
            ("samples".into(), num(pkg.poses.len() as f64)),
            ("seed".into(), num(seed as f64)),
            ("trainer".into(), Json::Obj(vec![
                ("binary".into(), Json::Str("deform-train".into())),
                ("version".into(), Json::Str(env!("CARGO_PKG_VERSION").into())),
            ])),
            ("validation_samples".into(), num(pkg.vposes.len() as f64)),
        ];
        if gram {
            // recorded only on the gram path: the default path's
            // manifest bytes are unchanged, so existing packages
            // retrain byte-identically (T4a control).
            training_pairs.push(("svd_path".into(), Json::Str("gram".into())));
        }
        set(&mut manifest_pairs, "training", Json::Obj(training_pairs));
    }

    set(&mut manifest_pairs, "regions", Json::Arr(region_metas));
    if pkg.class == "DFA4" {
        set(&mut manifest_pairs, "training", Json::Obj(vec![
            ("exemplars".into(), num(pkg.poses.len() as f64)),
            ("ladder_results".into(), Json::Obj(ladder_map.clone())),
            ("trainer".into(), Json::Obj(vec![
                ("binary".into(), Json::Str("deform-train".into())),
                ("version".into(), Json::Str(env!("CARGO_PKG_VERSION").into())),
            ])),
            ("validation_samples".into(), num(pkg.vposes.len() as f64)),
        ]));
    }

    write_out(&format!("{out_dir}/basis.f64le"), &basis_bytes);
    write_out(&format!("{out_dir}/model.bin"), &model_bytes);
    let manifest = Json::Obj(manifest_pairs);
    let mut s = String::new();
    json_write(&manifest, 0, &mut s);
    s.push('\n');
    write_out(&format!("{out_dir}/artefact.json"), s.as_bytes());
    println!(
        "artefact frozen: class {} basis sha256 {} model.bin sha256 {}",
        pkg.class,
        hex(&sha256::sha256(&basis_bytes)),
        hex(&sha256::sha256(&model_bytes))
    );
}
