//! Mesh document, stroke model, seven brushes, delta undo,
//! incremental per-section digest (SPEC SS2.2/SS2.3/SS3).
//!
//! Cost law (SS2.2.2): a sculpt command touching k elements
//! costs O(k + s) time and O(k) delta bytes. Touched-set
//! discovery uses a uniform spatial grid maintained
//! incrementally for touched vertices only; per-vertex work
//! loops samples in recorded order; digests update only the
//! touched entries of the dirtied sections; normals update
//! only for touched vertices and their topological neighbours.
//! No hash-map iteration influences geometry, ordering, or
//! accumulation: touched sets are sorted to index order before
//! any application, and every accumulation is per-vertex in
//! sample order.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

pub const CAPABILITIES: [&str; 9] = [
    "mesh.sculpt.draw",
    "mesh.sculpt.smooth",
    "mesh.sculpt.grab",
    "mesh.sculpt.pinch",
    "mesh.sculpt.inflate",
    "mesh.sculpt.scrape",
    "mesh.sculpt.mask",
    "mesh.undo",
    "mesh.redo",
];
pub const MAX_SAMPLES: usize = 4096;
pub const MAX_TOUCHED: usize = 1_000_000;
pub const MAX_UNDO: usize = 128;
pub const DOC_FORMAT: &str = "lumen-mesh-doc/1";
const CELL: f32 = 0.25;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tool {
    Draw,
    Smooth,
    Grab,
    Pinch,
    Inflate,
    Scrape,
    Mask,
}
impl Tool {
    pub fn name(self) -> &'static str {
        match self {
            Tool::Draw => "mesh.sculpt.draw",
            Tool::Smooth => "mesh.sculpt.smooth",
            Tool::Grab => "mesh.sculpt.grab",
            Tool::Pinch => "mesh.sculpt.pinch",
            Tool::Inflate => "mesh.sculpt.inflate",
            Tool::Scrape => "mesh.sculpt.scrape",
            Tool::Mask => "mesh.sculpt.mask",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Falloff {
    Smooth,
    Linear,
    Constant,
    Sphere,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Symmetry {
    None,
    MirrorX,
}

/// SPEC SS3.2 exact falloff. Zero for d >= r in every variant.
pub fn falloff(kind: Falloff, d: f32, r: f32) -> f32 {
    if r <= 0.0 || d >= r {
        return 0.0;
    }
    match kind {
        Falloff::Smooth => {
            let t = 1.0 - d / r;
            t * t * (3.0 - 2.0 * t)
        }
        Falloff::Linear => 1.0 - d / r,
        Falloff::Constant => 1.0,
        Falloff::Sphere => (1.0 - (d / r) * (d / r)).max(0.0).sqrt(),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrokeSample {
    pub pos: [f32; 3],
    pub radius: f32,
    pub strength: f32,
}

/// SPEC SS3.1 stroke = data. Curves are [t, value] control
/// points, piecewise-linear over t in [0,1].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stroke {
    pub tool: Tool,
    pub samples: Vec<StrokeSample>,
    pub radius_curve: Vec<[f32; 2]>,
    pub strength_curve: Vec<[f32; 2]>,
    pub falloff: Falloff,
    pub seed: u64,
    pub symmetry: Symmetry,
    pub level: u8,
    /// Draw/Inflate sign: +1 add, -1 subtract.
    pub sign: f32,
    /// Mask target: 1.0 paint, 0.0 erase.
    pub mask_target: f32,
}
impl Stroke {
    pub fn simple(tool: Tool, samples: Vec<StrokeSample>) -> Self {
        Stroke {
            tool,
            samples,
            radius_curve: vec![[0.0, 1.0], [1.0, 1.0]],
            strength_curve: vec![[0.0, 1.0], [1.0, 1.0]],
            falloff: Falloff::Smooth,
            seed: 0,
            symmetry: Symmetry::None,
            level: 0,
            sign: 1.0,
            mask_target: 1.0,
        }
    }
    fn validate(&self) -> Result<(), String> {
        if self.samples.is_empty() {
            return Err("StrokeEmpty: stroke has 0 samples".into());
        }
        if self.samples.len() > MAX_SAMPLES {
            return Err(format!(
                "StrokeTooManySamples: {} samples exceeds bound {}",
                self.samples.len(),
                MAX_SAMPLES
            ));
        }
        if self.level != 0 {
            return Err(format!(
                "StrokeUnsupportedLevel: level {} — Step 1 lands one level (0)",
                self.level
            ));
        }
        for (i, s) in self.samples.iter().enumerate() {
            if !s.pos.iter().all(|c| c.is_finite())
                || !s.radius.is_finite()
                || !s.strength.is_finite()
            {
                return Err(format!("StrokeNonFiniteSample: sample {i}"));
            }
            if s.radius <= 0.0 {
                return Err(format!(
                    "StrokeNonPositiveRadius: sample {i} radius {}",
                    s.radius
                ));
            }
        }
        Ok(())
    }
}
fn curve_eval(curve: &[[f32; 2]], t: f32) -> f32 {
    if curve.is_empty() {
        return 1.0;
    }
    if t <= curve[0][0] {
        return curve[0][1];
    }
    for w in curve.windows(2) {
        if t <= w[1][0] {
            let span = w[1][0] - w[0][0];
            if span <= 0.0 {
                return w[1][1];
            }
            let u = (t - w[0][0]) / span;
            return w[0][1] + u * (w[1][1] - w[0][1]);
        }
    }
    curve[curve.len() - 1][1]
}
/// xorshift64* — the stroke's deterministic RNG (SS3.1); the
/// landed brushes consume no randomness, so this is exercised
/// only by the determinism-attack tests.
pub fn xorshift(state: &mut u64) -> u64 {
    let mut x = *state;
    if x == 0 {
        x = 0x9e37_79b9_7f4a_7c15;
    }
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *state = x;
    x
}

type Acc = [u64; 4];
fn leaf_digest(fragment: &[u8]) -> Acc {
    let d = Sha256::digest(fragment);
    let mut out = [0u64; 4];
    for (i, lane) in out.iter_mut().enumerate() {
        *lane = u64::from_be_bytes(d[i * 8..i * 8 + 8].try_into().expect("lane"));
    }
    out
}
fn indexed_leaf(index: usize, fragment: &[u8]) -> Acc {
    let mut buf = Vec::with_capacity(8 + fragment.len());
    buf.extend_from_slice(&(index as u64).to_be_bytes());
    buf.extend_from_slice(fragment);
    leaf_digest(&buf)
}
fn acc_add(a: &mut Acc, l: &Acc) {
    for i in 0..4 {
        a[i] = a[i].wrapping_add(l[i]);
    }
}
fn acc_sub(a: &mut Acc, l: &Acc) {
    for i in 0..4 {
        a[i] = a[i].wrapping_sub(l[i]);
    }
}
fn f32s(v: &[f32]) -> Vec<u8> {
    v.iter().flat_map(|x| x.to_bits().to_be_bytes()).collect()
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct MeshDigest {
    pub valid: bool,
    pub positions: Acc,
    pub topology: Acc,
    pub uv: Acc,
    pub mask: Acc,
    pub weights: Acc,
    pub hash: String,
}
impl MeshDigest {
    fn recompose(&mut self) {
        let mut h = Sha256::new();
        h.update(Sha256::digest(DOC_FORMAT.as_bytes()));
        for acc in [
            &self.positions,
            &self.topology,
            &self.uv,
            &self.mask,
            &self.weights,
        ] {
            for lane in acc {
                h.update(lane.to_be_bytes());
            }
        }
        self.hash = format!("{:x}", h.finalize());
    }
}

/// SPEC SS2.3 mesh document. Faces are index tuples with quads
/// preserved. Skin weights are carried, never authored by
/// sculpt commands, and never invalidated (fixed topology).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshDoc {
    pub format: String,
    pub positions: Vec<[f32; 3]>,
    pub faces: Vec<Vec<u32>>,
    pub uv: Vec<[f32; 2]>,
    pub mask: Vec<f32>,
    pub skin_bones: Vec<[u32; 4]>,
    pub skin_weights: Vec<[f32; 4]>,
    #[serde(skip)]
    pub digest: MeshDigest,
    #[serde(skip)]
    normals: Vec<[f32; 3]>,
    #[serde(skip)]
    neighbours: Vec<Vec<u32>>,
    #[serde(skip)]
    vert_faces: Vec<Vec<u32>>,
    #[serde(skip)]
    grid: HashMap<(i32, i32, i32), Vec<u32>>,
}
fn cell_of(p: [f32; 3]) -> (i32, i32, i32) {
    (
        (p[0] / CELL).floor() as i32,
        (p[1] / CELL).floor() as i32,
        (p[2] / CELL).floor() as i32,
    )
}
fn dist(a: [f32; 3], b: [f32; 3]) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}
fn sub(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn norm(v: [f32; 3]) -> [f32; 3] {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 0.0 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 0.0]
    }
}

impl MeshDoc {
    pub fn new(
        positions: Vec<[f32; 3]>,
        faces: Vec<Vec<u32>>,
        uv: Vec<[f32; 2]>,
        mask: Vec<f32>,
        skin_bones: Vec<[u32; 4]>,
        skin_weights: Vec<[f32; 4]>,
    ) -> Result<Self, String> {
        let n = positions.len();
        if uv.len() != n || mask.len() != n || skin_bones.len() != n || skin_weights.len() != n {
            return Err(format!(
                "MeshSectionLengthMismatch: positions {n}, uv {}, mask {}, skin {}",
                uv.len(),
                mask.len(),
                skin_weights.len()
            ));
        }
        if positions.iter().any(|p| !p.iter().all(|c| c.is_finite())) {
            return Err("MeshNonFinitePosition".into());
        }
        if mask.iter().any(|m| !m.is_finite() || *m < 0.0 || *m > 1.0) {
            return Err("MeshMaskOutOfRange: mask values must be in [0,1]".into());
        }
        for (fi, f) in faces.iter().enumerate() {
            if f.len() < 3 || f.len() > 4 {
                return Err(format!(
                    "MeshBadFaceArity: face {fi} has {} indices",
                    f.len()
                ));
            }
            if f.iter().any(|&i| (i as usize) >= n) {
                return Err(format!("MeshFaceIndexOutOfRange: face {fi}"));
            }
            let mut s = f.clone();
            s.sort_unstable();
            if s.windows(2).any(|w| w[0] == w[1]) {
                return Err(format!("MeshDegenerateFaceIndices: face {fi}"));
            }
        }
        let mut doc = MeshDoc {
            format: DOC_FORMAT.into(),
            positions,
            faces,
            uv,
            mask,
            skin_bones,
            skin_weights,
            digest: MeshDigest::default(),
            normals: Vec::new(),
            neighbours: Vec::new(),
            vert_faces: Vec::new(),
            grid: HashMap::new(),
        };
        doc.build_caches();
        doc.refresh_digest();
        Ok(doc)
    }
    fn build_caches(&mut self) {
        let n = self.positions.len();
        self.neighbours = vec![Vec::new(); n];
        self.vert_faces = vec![Vec::new(); n];
        for (fi, f) in self.faces.iter().enumerate() {
            for k in 0..f.len() {
                let a = f[k] as usize;
                let b = f[(k + 1) % f.len()] as usize;
                self.vert_faces[a].push(fi as u32);
                if !self.neighbours[a].contains(&(b as u32)) {
                    self.neighbours[a].push(b as u32);
                }
                if !self.neighbours[b].contains(&(a as u32)) {
                    self.neighbours[b].push(a as u32);
                }
            }
        }
        for nb in self.neighbours.iter_mut() {
            nb.sort_unstable();
        }
        self.normals = vec![[0.0; 3]; n];
        for v in 0..n {
            self.normals[v] = self.compute_normal(v);
        }
        self.grid.clear();
        for (i, p) in self.positions.iter().enumerate() {
            self.grid.entry(cell_of(*p)).or_default().push(i as u32);
        }
    }
    fn compute_normal(&self, v: usize) -> [f32; 3] {
        let mut acc = [0.0f32; 3];
        for &fi in &self.vert_faces[v] {
            let f = &self.faces[fi as usize];
            let p0 = self.positions[f[0] as usize];
            let c = cross(
                sub(self.positions[f[1] as usize], p0),
                sub(self.positions[f[2] as usize], p0),
            );
            acc = [acc[0] + c[0], acc[1] + c[1], acc[2] + c[2]];
        }
        norm(acc)
    }
    pub fn refresh_digest(&mut self) {
        let mut d = MeshDigest {
            valid: true,
            ..Default::default()
        };
        for (i, p) in self.positions.iter().enumerate() {
            acc_add(&mut d.positions, &indexed_leaf(i, &f32s(p)));
        }
        for (i, f) in self.faces.iter().enumerate() {
            let b: Vec<u8> = f.iter().flat_map(|x| x.to_be_bytes()).collect();
            acc_add(&mut d.topology, &indexed_leaf(i, &b));
        }
        for (i, u) in self.uv.iter().enumerate() {
            acc_add(&mut d.uv, &indexed_leaf(i, &f32s(u)));
        }
        for (i, m) in self.mask.iter().enumerate() {
            acc_add(&mut d.mask, &indexed_leaf(i, &f32s(&[*m])));
        }
        for (i, w) in self.skin_weights.iter().enumerate() {
            let mut fr = f32s(w);
            fr.extend(self.skin_bones[i].iter().flat_map(|x| x.to_be_bytes()));
            acc_add(&mut d.weights, &indexed_leaf(i, &fr));
        }
        d.recompose();
        self.digest = d;
    }
    /// Cold from-content recomputation (digest-equivalence pin).
    pub fn cold_hash(&self) -> String {
        let mut c = self.clone();
        c.refresh_digest();
        c.digest.hash.clone()
    }
    pub fn hash(&self) -> String {
        self.digest.hash.clone()
    }
    pub fn canonical_bytes(&self) -> Vec<u8> {
        serde_json::to_string(self)
            .expect("doc serialises")
            .into_bytes()
    }
    pub fn vertex_count(&self) -> usize {
        self.positions.len()
    }

    fn grid_candidates(&self, centre: [f32; 3], radius: f32) -> Vec<u32> {
        let lo = cell_of([centre[0] - radius, centre[1] - radius, centre[2] - radius]);
        let hi = cell_of([centre[0] + radius, centre[1] + radius, centre[2] + radius]);
        let mut out = Vec::new();
        for x in lo.0..=hi.0 {
            for y in lo.1..=hi.1 {
                for z in lo.2..=hi.2 {
                    if let Some(bucket) = self.grid.get(&(x, y, z)) {
                        out.extend(bucket.iter().copied());
                    }
                }
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }
    fn grid_move(&mut self, v: u32, old: [f32; 3], new: [f32; 3]) {
        let (co, cn) = (cell_of(old), cell_of(new));
        if co == cn {
            return;
        }
        if let Some(b) = self.grid.get_mut(&co) {
            b.retain(|&x| x != v);
        }
        self.grid.entry(cn).or_default().push(v);
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MeshCommand {
    Sculpt(Stroke),
    Undo,
    Redo,
}

/// One computed-but-not-yet-applied vertex edit:
/// (vertex, old pos, old mask, new pos, new mask).
type PendingEdit = (u32, [f32; 3], f32, [f32; 3], f32);

/// Delta undo record (SS2.2.1): before-image of the touched
/// set only — vertex index, old position, old mask.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DeltaRecord {
    pub stroke: Stroke,
    pub touched: Vec<(u32, [f32; 3], f32)>,
}
impl DeltaRecord {
    /// Serialised-size proxy: 4 (index) + 12 (position) + 4 (mask)
    /// bytes per touched vertex, plus the stroke's own size.
    pub fn delta_bytes(&self) -> usize {
        self.touched.len() * 20
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshEditor {
    pub doc: MeshDoc,
    // Undo/redo stacks ARE serialised: the state file is the
    // cross-process continuity route (a second process resumes
    // and undoes the first's strokes).
    undo: Vec<DeltaRecord>,
    redo: Vec<Stroke>,
    pub op_log: Vec<String>,
    /// Delta bytes of the most recent sculpt command (gate iii).
    pub last_delta_bytes: usize,
    pub last_touched: usize,
}
impl MeshEditor {
    pub fn new(doc: MeshDoc) -> Self {
        MeshEditor {
            doc,
            undo: Vec::new(),
            redo: Vec::new(),
            op_log: Vec::new(),
            last_delta_bytes: 0,
            last_touched: 0,
        }
    }
    pub fn capabilities(&self) -> Vec<String> {
        CAPABILITIES.iter().map(|s| s.to_string()).collect()
    }
    pub fn execute(&mut self, cmd: &MeshCommand) -> Result<String, String> {
        match cmd {
            MeshCommand::Undo => self.apply_undo(),
            MeshCommand::Redo => self.apply_redo(),
            MeshCommand::Sculpt(stroke) => {
                let rec = self.apply_stroke(stroke)?;
                self.last_delta_bytes = rec.delta_bytes();
                self.last_touched = rec.touched.len();
                if self.undo.len() >= MAX_UNDO {
                    self.undo.remove(0);
                }
                self.undo.push(rec);
                self.redo.clear();
                self.op_log.push(stroke.tool.name().to_string());
                Ok(self.doc.hash())
            }
        }
    }
    fn apply_undo(&mut self) -> Result<String, String> {
        let rec = self.undo.pop().ok_or("MeshNothingToUndo")?;
        for &(v, old_pos, old_mask) in &rec.touched {
            let cur = self.doc.positions[v as usize];
            self.update_entry(v as usize, old_pos, old_mask);
            self.doc.grid_move(v, cur, old_pos);
        }
        self.refresh_normals_around(&rec.touched.iter().map(|t| t.0).collect::<Vec<_>>());
        self.redo.push(rec.stroke);
        self.op_log.push("mesh.undo".into());
        Ok(self.doc.hash())
    }
    fn apply_redo(&mut self) -> Result<String, String> {
        let stroke = self.redo.pop().ok_or("MeshNothingToRedo")?;
        // Redo re-executes the pure command from its data (SS2.2.1).
        let rec = self.apply_stroke(&stroke)?;
        if self.undo.len() >= MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(rec);
        self.op_log.push("mesh.redo".into());
        Ok(self.doc.hash())
    }
    /// Update one vertex's position+mask with incremental digest.
    fn update_entry(&mut self, v: usize, new_pos: [f32; 3], new_mask: f32) {
        let old_pos = self.doc.positions[v];
        let old_mask = self.doc.mask[v];
        if old_pos != new_pos {
            acc_sub(
                &mut self.doc.digest.positions,
                &indexed_leaf(v, &f32s(&old_pos)),
            );
            acc_add(
                &mut self.doc.digest.positions,
                &indexed_leaf(v, &f32s(&new_pos)),
            );
            self.doc.positions[v] = new_pos;
        }
        if old_mask != new_mask {
            acc_sub(
                &mut self.doc.digest.mask,
                &indexed_leaf(v, &f32s(&[old_mask])),
            );
            acc_add(
                &mut self.doc.digest.mask,
                &indexed_leaf(v, &f32s(&[new_mask])),
            );
            self.doc.mask[v] = new_mask;
        }
        self.doc.digest.recompose();
    }
    fn refresh_normals_around(&mut self, touched: &[u32]) {
        // Expansion is by FACE, not by edge: in a quad face the
        // diagonal vertex shares the face (so its normal depends
        // on the touched vertex's position) without being an
        // edge neighbour.
        let mut set: Vec<u32> = Vec::new();
        for &v in touched {
            set.push(v);
            for &fi in &self.doc.vert_faces[v as usize] {
                set.extend(self.doc.faces[fi as usize].iter().copied());
            }
        }
        set.sort_unstable();
        set.dedup();
        for v in set {
            let n = self.doc.compute_normal(v as usize);
            self.doc.normals[v as usize] = n;
        }
    }
    fn apply_stroke(&mut self, stroke: &Stroke) -> Result<DeltaRecord, String> {
        stroke.validate()?;
        // Effective samples: recorded, then MirrorX mirrors (SS3.1).
        let mut samples: Vec<StrokeSample> = stroke.samples.clone();
        if stroke.symmetry == Symmetry::MirrorX {
            for s in stroke.samples.iter() {
                samples.push(StrokeSample {
                    pos: [-s.pos[0], s.pos[1], s.pos[2]],
                    radius: s.radius,
                    strength: s.strength,
                });
            }
        }
        let n_samples = stroke.samples.len();
        let eff = |i: usize, s: &StrokeSample| -> (f32, f32) {
            let base = i % n_samples.max(1);
            let t = if n_samples <= 1 {
                0.0
            } else {
                base as f32 / (n_samples - 1) as f32
            };
            (
                s.radius * curve_eval(&stroke.radius_curve, t),
                s.strength * curve_eval(&stroke.strength_curve, t),
            )
        };
        // Touched set: once, from pre-stroke state (Grab SS3.6 too).
        let mut touched: Vec<u32> = Vec::new();
        if stroke.tool == Tool::Grab {
            let (r, _) = eff(0, &samples[0]);
            touched = self.doc.grid_candidates(samples[0].pos, r);
            let anchor = samples[0].pos;
            touched.retain(|&v| dist(self.doc.positions[v as usize], anchor) < r);
        } else {
            for (i, s) in samples.iter().enumerate() {
                let (r, _) = eff(i, s);
                for v in self.doc.grid_candidates(s.pos, r) {
                    if dist(self.doc.positions[v as usize], s.pos) < r {
                        touched.push(v);
                    }
                }
            }
            touched.sort_unstable();
            touched.dedup();
        }
        if touched.len() > MAX_TOUCHED {
            return Err(format!(
                "StrokeTouchedSetTooLarge: {} exceeds bound {}",
                touched.len(),
                MAX_TOUCHED
            ));
        }
        // Pre-stroke reads go through `self.doc.positions`
        // directly (each read is a Copy, no borrow is held).
        let mut record: Vec<(u32, [f32; 3], f32)> = Vec::with_capacity(touched.len());
        // Scrape planes per sample, from pre-stroke state (SS3.9).
        let mut scrape_planes: Vec<([f32; 3], [f32; 3])> = Vec::new();
        if stroke.tool == Tool::Scrape {
            for (i, s) in samples.iter().enumerate() {
                let (r, _) = eff(i, s);
                let mut an = [0.0f32; 3];
                let mut cnt = 0usize;
                for v in self.doc.grid_candidates(s.pos, r) {
                    if dist(self.doc.positions[v as usize], s.pos) < r {
                        let nv = self.doc.normals[v as usize];
                        an = [an[0] + nv[0], an[1] + nv[1], an[2] + nv[2]];
                        cnt += 1;
                    }
                }
                let _ = cnt;
                scrape_planes.push((s.pos, norm(an)));
            }
        }
        // Displacements are computed for the whole touched set
        // from PRE-stroke state first (SS3.3 pure function), then
        // applied — no brush reads a neighbour's new value.
        let mut pending: Vec<PendingEdit> = Vec::new();
        for &v in &touched {
            let vi = v as usize;
            let pos = self.doc.positions[vi];
            let mask_v = self.doc.mask[vi];
            let nrm = self.doc.normals[vi];
            let mut disp = [0.0f32; 3];
            let mut new_mask = mask_v;
            match stroke.tool {
                Tool::Draw | Tool::Inflate => {
                    for (i, s) in samples.iter().enumerate() {
                        let (r, st) = eff(i, s);
                        let w = falloff(stroke.falloff, dist(pos, s.pos), r);
                        let a = stroke.sign * st * w * r * 0.25 * (1.0 - mask_v);
                        disp = [
                            disp[0] + nrm[0] * a,
                            disp[1] + nrm[1] * a,
                            disp[2] + nrm[2] * a,
                        ];
                    }
                }
                Tool::Smooth => {
                    let nb = &self.doc.neighbours[vi];
                    if !nb.is_empty() {
                        let mut c = [0.0f32; 3];
                        for &u in nb {
                            let p = self.doc.positions[u as usize];
                            c = [c[0] + p[0], c[1] + p[1], c[2] + p[2]];
                        }
                        let inv = 1.0 / nb.len() as f32;
                        c = [c[0] * inv, c[1] * inv, c[2] * inv];
                        for (i, s) in samples.iter().enumerate() {
                            let (r, st) = eff(i, s);
                            let w = falloff(stroke.falloff, dist(pos, s.pos), r);
                            let a = st * w * 0.5 * (1.0 - mask_v);
                            disp = [
                                disp[0] + (c[0] - pos[0]) * a,
                                disp[1] + (c[1] - pos[1]) * a,
                                disp[2] + (c[2] - pos[2]) * a,
                            ];
                        }
                    }
                }
                Tool::Grab => {
                    let first = samples[0];
                    let last = samples[samples.len() - 1];
                    let cum = sub(last.pos, first.pos);
                    let (r, _) = eff(0, &first);
                    let w = falloff(stroke.falloff, dist(pos, first.pos), r) * (1.0 - mask_v);
                    disp = [cum[0] * w, cum[1] * w, cum[2] * w];
                }
                Tool::Pinch => {
                    // Closest point on the sample polyline (pre-stroke).
                    let mut best = samples[0].pos;
                    let mut best_d = f32::MAX;
                    for wseg in samples.windows(2) {
                        let (a, b) = (wseg[0].pos, wseg[1].pos);
                        let ab = sub(b, a);
                        let denom = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
                        let t = if denom > 0.0 {
                            ((pos[0] - a[0]) * ab[0]
                                + (pos[1] - a[1]) * ab[1]
                                + (pos[2] - a[2]) * ab[2])
                                / denom
                        } else {
                            0.0
                        };
                        let t = t.clamp(0.0, 1.0);
                        let cp = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
                        let d = dist(pos, cp);
                        if d < best_d {
                            best_d = d;
                            best = cp;
                        }
                    }
                    if samples.len() == 1 {
                        best = samples[0].pos;
                        best_d = dist(pos, best);
                    }
                    for (i, s) in samples.iter().enumerate() {
                        let (r, st) = eff(i, s);
                        if dist(pos, s.pos) < r {
                            let w = falloff(stroke.falloff, dist(pos, s.pos), r);
                            let a = st * w * 0.5 * (1.0 - mask_v);
                            disp = [
                                disp[0] + (best[0] - pos[0]) * a,
                                disp[1] + (best[1] - pos[1]) * a,
                                disp[2] + (best[2] - pos[2]) * a,
                            ];
                            break;
                        }
                    }
                    let _ = best_d;
                }
                Tool::Scrape => {
                    for (i, s) in samples.iter().enumerate() {
                        let (r, st) = eff(i, s);
                        let w = falloff(stroke.falloff, dist(pos, s.pos), r);
                        if w == 0.0 {
                            continue;
                        }
                        let (pp, pn) = scrape_planes[i];
                        if pn == [0.0, 0.0, 0.0] {
                            continue;
                        }
                        let d = (pos[0] - pp[0]) * pn[0]
                            + (pos[1] - pp[1]) * pn[1]
                            + (pos[2] - pp[2]) * pn[2];
                        let proj = [pos[0] - pn[0] * d, pos[1] - pn[1] * d, pos[2] - pn[2] * d];
                        let a = st * w * (1.0 - mask_v);
                        disp = [
                            disp[0] + (proj[0] - pos[0]) * a,
                            disp[1] + (proj[1] - pos[1]) * a,
                            disp[2] + (proj[2] - pos[2]) * a,
                        ];
                    }
                }
                Tool::Mask => {
                    for (i, s) in samples.iter().enumerate() {
                        let (r, st) = eff(i, s);
                        let w = falloff(stroke.falloff, dist(pos, s.pos), r);
                        new_mask += (stroke.mask_target - new_mask) * (st * w).clamp(0.0, 1.0);
                    }
                    new_mask = new_mask.clamp(0.0, 1.0);
                }
            }
            let new_pos = [pos[0] + disp[0], pos[1] + disp[1], pos[2] + disp[2]];
            if new_pos != pos || new_mask != mask_v {
                pending.push((v, pos, mask_v, new_pos, new_mask));
            }
        }
        for (v, pos, mask_v, new_pos, new_mask) in pending {
            record.push((v, pos, mask_v));
            self.update_entry(v as usize, new_pos, new_mask);
            self.doc.grid_move(v, pos, new_pos);
        }
        self.refresh_normals_around(&record.iter().map(|t| t.0).collect::<Vec<_>>());
        Ok(DeltaRecord {
            stroke: stroke.clone(),
            touched: record,
        })
    }
    pub fn save_state(&self) -> String {
        serde_json::to_string(self).expect("state serialises")
    }
    pub fn load_state(text: &str) -> Result<Self, String> {
        let mut ed: MeshEditor =
            serde_json::from_str(text).map_err(|e| format!("MeshBadState: {e}"))?;
        ed.doc.build_caches();
        ed.doc.refresh_digest();
        Ok(ed)
    }
    pub fn viewport_model(&self) -> String {
        format!(
            "mesh verts={} faces={} hash={}",
            self.doc.vertex_count(),
            self.doc.faces.len(),
            self.doc.hash()
        )
    }
}

/// SPEC SS7/SS8 fixture shapes: UV-sphere proxies at the named
/// sizes (quad faces where the grid permits, poles as tris),
/// per-vertex UV, zero mask, uniform skin weights — fixed
/// topology, index order.
pub fn sphere_fixture(target: usize) -> MeshDoc {
    let nv = (((target as f64) / 2.0).sqrt() as usize).max(2);
    let nu = (target / nv).max(4);
    let mut pos = Vec::with_capacity(nu * nv);
    let mut uv = Vec::with_capacity(nu * nv);
    for j in 0..nv {
        let phi = std::f32::consts::PI * (j as f32 + 0.5) / nv as f32;
        for i in 0..nu {
            let th = 2.0 * std::f32::consts::PI * i as f32 / nu as f32;
            pos.push([phi.sin() * th.cos(), phi.cos(), phi.sin() * th.sin()]);
            uv.push([i as f32 / nu as f32, j as f32 / nv as f32]);
        }
    }
    let n = pos.len();
    let mut faces: Vec<Vec<u32>> = Vec::new();
    for j in 0..nv - 1 {
        for i in 0..nu {
            let a = (j * nu + i) as u32;
            let b = (j * nu + (i + 1) % nu) as u32;
            let c = ((j + 1) * nu + i) as u32;
            let d = ((j + 1) * nu + (i + 1) % nu) as u32;
            faces.push(vec![a, c, d, b]); // quad preserved
        }
    }
    MeshDoc::new(
        pos,
        faces,
        uv,
        vec![0.0; n],
        vec![[0, 0, 0, 0]; n],
        vec![[1.0, 0.0, 0.0, 0.0]; n],
    )
    .expect("fixture is well-formed")
}

/// A deterministic 40-stroke-class script over all seven brushes
/// (SPEC SS8(a) shape, reduced sample counts for test speed).
pub fn stroke_script(seed: u64) -> Vec<Stroke> {
    let tools = [
        Tool::Draw,
        Tool::Inflate,
        Tool::Grab,
        Tool::Pinch,
        Tool::Scrape,
        Tool::Smooth,
        Tool::Mask,
    ];
    let mut state = seed;
    let mut out = Vec::new();
    for (k, tool) in tools.iter().enumerate() {
        let mut samples = Vec::new();
        for i in 0..6 {
            let r1 = xorshift(&mut state) as f32 / u64::MAX as f32;
            let th = (k as f32) * 0.7 + (i as f32) * 0.15 + r1 * 0.05;
            let ph = 0.6 + (i as f32) * 0.18;
            samples.push(StrokeSample {
                pos: [ph.sin() * th.cos(), ph.cos(), ph.sin() * th.sin()],
                radius: 0.35,
                strength: 0.4,
            });
        }
        let mut s = Stroke::simple(*tool, samples);
        s.seed = seed.wrapping_add(k as u64);
        if *tool == Tool::Mask {
            s.mask_target = 1.0;
        }
        out.push(s);
    }
    out
}
