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

pub const CAPABILITIES: [&str; 28] = [
    "mesh.sculpt.set_level",
    "mesh.sculpt.draw",
    "mesh.sculpt.smooth",
    "mesh.sculpt.grab",
    "mesh.sculpt.pinch",
    "mesh.sculpt.inflate",
    "mesh.sculpt.scrape",
    "mesh.sculpt.mask",
    "mesh.repair.merge_duplicates",
    "mesh.repair.weld",
    "mesh.repair.fill_holes",
    "mesh.repair.remove_degenerate",
    "mesh.repair.fix_normals",
    "mesh.repair.make_manifold",
    "mesh.retopo.begin",
    "mesh.retopo.project",
    "mesh.retopo.quad_patch",
    "mesh.retopo.quad_extend",
    "mesh.retopo.relax",
    "mesh.retopo.commit",
    "mesh.uv.seam_mark",
    "mesh.uv.seam_clear",
    "mesh.uv.unwrap",
    "mesh.uv.pack",
    "mesh.uv.pack_regions",
    "mesh.uv.repair",
    "mesh.undo",
    "mesh.redo",
];
pub const MAX_SAMPLES: usize = 4096;
pub const MAX_TOUCHED: usize = 1_000_000;
pub const MAX_UNDO: usize = 128;
/// Step 2 bound: subdivision levels 0..=MAX_LEVEL.
pub const MAX_LEVEL: u8 = 4;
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

/// One subdivision level's stored buffers (Step 2). The ACTIVE
/// level's buffers live in MeshDoc's own fields; every other
/// level sits in `levels[level]` (the active slot is an empty
/// placeholder, so serialisation stays index-ordered and
/// deterministic). `accs` are that level's per-section digest
/// accumulators [positions, topology, uv, mask, weights].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StoredLevel {
    pub positions: Vec<[f32; 3]>,
    pub faces: Vec<Vec<u32>>,
    pub uv: Vec<[f32; 2]>,
    pub mask: Vec<f32>,
    pub skin_bones: Vec<[u32; 4]>,
    pub skin_weights: Vec<[f32; 4]>,
    /// Step 3: UV seam list carried per level (active level's
    /// seams live in MeshDoc::seams; other levels park theirs here).
    pub seams: Vec<[u32; 2]>,
    pub accs: [[u64; 4]; 5],
}
impl StoredLevel {
    fn empty() -> Self {
        StoredLevel { positions: Vec::new(), faces: Vec::new(), uv: Vec::new(),
            mask: Vec::new(), skin_bones: Vec::new(), skin_weights: Vec::new(),
            seams: Vec::new(), accs: [[0; 4]; 5] }
    }
}
fn section_accs(positions: &[[f32; 3]], faces: &[Vec<u32>], uv: &[[f32; 2]],
    mask: &[f32], skin_bones: &[[u32; 4]], skin_weights: &[[f32; 4]]) -> [[u64; 4]; 5] {
    let mut a = [[0u64; 4]; 5];
    for (i, p) in positions.iter().enumerate() { acc_add(&mut a[0], &indexed_leaf(i, &f32s(p))); }
    for (i, f) in faces.iter().enumerate() {
        let b: Vec<u8> = f.iter().flat_map(|x| x.to_be_bytes()).collect();
        acc_add(&mut a[1], &indexed_leaf(i, &b));
    }
    for (i, u) in uv.iter().enumerate() { acc_add(&mut a[2], &indexed_leaf(i, &f32s(u))); }
    for (i, m) in mask.iter().enumerate() { acc_add(&mut a[3], &indexed_leaf(i, &f32s(&[*m]))); }
    for (i, w) in skin_weights.iter().enumerate() {
        let mut fr = f32s(w);
        fr.extend(skin_bones[i].iter().flat_map(|x| x.to_be_bytes()));
        acc_add(&mut a[4], &indexed_leaf(i, &fr));
    }
    a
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
    /// Per-region packing (Owner ruling 2026-12-26, gate
    /// (c)): atlas index per vertex, written wholesale by
    /// every pack — the single-atlas pack writes all
    /// zeros, the per-region pack writes each chart's
    /// region atlas. Empty means "never packed": readers
    /// treat a missing entry as atlas 0. Serialised with
    /// the document so a multi-atlas artefact survives
    /// its round trip; not one of the digest sections,
    /// like `seams`.
    #[serde(default)]
    pub uv_atlas: Vec<u32>,
    pub mask: Vec<f32>,
    pub skin_bones: Vec<[u32; 4]>,
    pub skin_weights: Vec<[f32; 4]>,
    /// Step 2 multiresolution stack: one slot per level; the
    /// active level's slot is the empty placeholder and its
    /// buffers are the fields above.
    /// Step 3 (SPEC SS6): UV seam edges on the active level,
    /// as sorted vertex pairs, kept in index order.
    #[serde(default)]
    pub seams: Vec<[u32; 2]>,
    pub levels: Vec<StoredLevel>,
    pub active_level: usize,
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
            uv_atlas: Vec::new(),
            mask,
            skin_bones,
            skin_weights,
            seams: Vec::new(),
            levels: vec![StoredLevel::empty()],
            active_level: 0,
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
    pub(crate) fn build_caches(&mut self) {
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
    /// Document hash under lumen's ruled identity: recomposed
    /// from the per-section digests of EVERY level in level
    /// order, plus the active level index.
    fn compose_hash(&self, active: &MeshDigest) -> String {
        let mut h = Sha256::new();
        h.update(Sha256::digest(DOC_FORMAT.as_bytes()));
        h.update((self.active_level as u64).to_be_bytes());
        for lvl in 0..self.levels.len() {
            let accs: [[u64; 4]; 5] = if lvl == self.active_level {
                [active.positions, active.topology, active.uv, active.mask, active.weights]
            } else {
                self.levels[lvl].accs
            };
            for acc in &accs {
                for lane in acc { h.update(lane.to_be_bytes()); }
            }
        }
        format!("{:x}", h.finalize())
    }
    pub fn refresh_digest(&mut self) {
        let mut a = section_accs(&self.positions, &self.faces, &self.uv, &self.mask,
            &self.skin_bones, &self.skin_weights);
        // Step 3: seams are document data (SPEC SS6) — folded
        // into the topology section accumulator after the faces.
        for (i, e) in self.seams.iter().enumerate() {
            let b: Vec<u8> = e.iter().flat_map(|x| x.to_be_bytes()).collect();
            acc_add(&mut a[1], &indexed_leaf(self.faces.len() + i, &b));
        }
        let mut d = MeshDigest { valid: true, positions: a[0], topology: a[1],
            uv: a[2], mask: a[3], weights: a[4], hash: String::new() };
        d.recompose();
        let combined = self.compose_hash(&d);
        d.hash = combined;
        self.digest = d;
    }
    /// Cold from-content recomputation (digest-equivalence pin):
    /// every level's section accs recomputed from its buffers.
    pub fn cold_hash(&self) -> String {
        let mut c = self.clone();
        for lvl in 0..c.levels.len() {
            if lvl != c.active_level {
                let a = { let l = &c.levels[lvl];
                    section_accs(&l.positions, &l.faces, &l.uv,
                        &l.mask, &l.skin_bones, &l.skin_weights) };
                c.levels[lvl].accs = a;
            }
        }
        c.refresh_digest();
        c.digest.hash.clone()
    }
    pub fn level_count(&self) -> usize { self.levels.len() }
    /// Section-acc hash of one level's positions (isolation pin).
    pub fn level_position_hash(&self, lvl: usize) -> String {
        let acc = if lvl == self.active_level {
            self.digest.positions
        } else {
            self.levels[lvl].accs[0]
        };
        let mut h = Sha256::new();
        for lane in acc { h.update(lane.to_be_bytes()); }
        format!("{:x}", h.finalize())
    }
    /// Swap the active level: current buffers+accs are stored,
    /// the target's are loaded, caches rebuilt. O(level) for
    /// the cache rebuild; strokes never pay it (they address
    /// their recorded level through this swap only on a switch).
    pub fn switch_to(&mut self, lvl: usize) {
        if lvl == self.active_level { return; }
        let cur = StoredLevel {
            positions: std::mem::take(&mut self.positions),
            faces: std::mem::take(&mut self.faces),
            uv: std::mem::take(&mut self.uv),
            mask: std::mem::take(&mut self.mask),
            skin_bones: std::mem::take(&mut self.skin_bones),
            skin_weights: std::mem::take(&mut self.skin_weights),
            seams: std::mem::take(&mut self.seams),
            accs: [self.digest.positions, self.digest.topology, self.digest.uv,
                   self.digest.mask, self.digest.weights],
        };
        let old = self.active_level;
        self.levels[old] = cur;
        let next = std::mem::replace(&mut self.levels[lvl], StoredLevel::empty());
        self.positions = next.positions;
        self.faces = next.faces;
        self.uv = next.uv;
        self.mask = next.mask;
        self.skin_bones = next.skin_bones;
        self.skin_weights = next.skin_weights;
        self.seams = next.seams;
        self.active_level = lvl;
        self.build_caches();
        let mut d = MeshDigest { valid: true, positions: next.accs[0], topology: next.accs[1],
            uv: next.accs[2], mask: next.accs[3], weights: next.accs[4], hash: String::new() };
        d.recompose();
        let combined = self.compose_hash(&d);
        d.hash = combined;
        self.digest = d;
    }
    /// Deterministic 1-to-4 split of the level below `lvl`
    /// (which must be the current top), building level `lvl`.
    /// Rule (ledger, Step 2): new vertex buffer = source
    /// vertices first (indices preserved, attributes copied),
    /// then one edge-midpoint vertex per undirected edge in
    /// first-encounter order scanning faces in index order and
    /// edges in cyclic order, then one centre vertex per quad
    /// face in face order. Midpoint/centre attributes are the
    /// linear average of their parents (positions, UV, mask;
    /// skin weights slot-wise averaged then renormalised to
    /// sum 1, bone indices from the first/lowest-index parent).
    /// A quad [a,b,c,d] becomes [a,mab,ctr,mda],
    /// [mab,b,mbc,ctr], [ctr,mbc,c,mcd], [mda,ctr,mcd,d];
    /// a tri [a,b,c] becomes [a,mab,mca], [mab,b,mbc],
    /// [mca,mbc,c], [mab,mbc,mca]. Pure function of the source
    /// level: hash maps are lookup-only, never iterated.
    pub fn build_next_level(&mut self) {
        if self.active_level != self.levels.len() - 1 {
            let top = self.levels.len() - 1;
            self.switch_to(top);
        }
        let (sp, sf, suv, sm, sb, sw) = (self.positions.clone(), self.faces.clone(),
            self.uv.clone(), self.mask.clone(), self.skin_bones.clone(), self.skin_weights.clone());
        let avg_w = |ws: &[[f32; 4]]| -> [f32; 4] {
            let mut w = [0.0f32; 4];
            for x in ws { for i in 0..4 { w[i] += x[i] / ws.len() as f32; } }
            let sum: f32 = w.iter().sum();
            if sum > 0.0 { for i in 0..4 { w[i] /= sum; } }
            w
        };
        let mut pos = sp.clone(); let mut uv = suv.clone(); let mut mask = sm.clone();
        let mut bones = sb.clone(); let mut weights = sw.clone();
        let mut mid: HashMap<(u32, u32), u32> = HashMap::new();
        let mut face_mids: Vec<Vec<u32>> = Vec::with_capacity(sf.len());
        for f in &sf {
            let mut ms = Vec::with_capacity(f.len());
            for k in 0..f.len() {
                let (a, b) = (f[k], f[(k + 1) % f.len()]);
                let key = if a < b { (a, b) } else { (b, a) };
                let idx = *mid.entry(key).or_insert_with(|| {
                    let (ai, bi) = (a as usize, b as usize);
                    pos.push([(sp[ai][0] + sp[bi][0]) * 0.5, (sp[ai][1] + sp[bi][1]) * 0.5, (sp[ai][2] + sp[bi][2]) * 0.5]);
                    uv.push([(suv[ai][0] + suv[bi][0]) * 0.5, (suv[ai][1] + suv[bi][1]) * 0.5]);
                    mask.push((sm[ai] + sm[bi]) * 0.5);
                    bones.push(sb[ai]);
                    weights.push(avg_w(&[sw[ai], sw[bi]]));
                    (pos.len() - 1) as u32
                });
                ms.push(idx);
            }
            face_mids.push(ms);
        }
        let mut centres: Vec<Option<u32>> = Vec::with_capacity(sf.len());
        for f in &sf {
            if f.len() == 4 {
                let idx = pos.len() as u32;
                let mut p = [0.0f32; 3]; let mut u = [0.0f32; 2]; let mut m = 0.0f32;
                for &c in f { let ci = c as usize;
                    for i in 0..3 { p[i] += sp[ci][i] * 0.25; }
                    u[0] += suv[ci][0] * 0.25; u[1] += suv[ci][1] * 0.25; m += sm[ci] * 0.25; }
                pos.push(p); uv.push(u); mask.push(m);
                bones.push(sb[f[0] as usize]);
                weights.push(avg_w(&[sw[f[0] as usize], sw[f[1] as usize], sw[f[2] as usize], sw[f[3] as usize]]));
                centres.push(Some(idx));
            } else { centres.push(None); }
        }
        let mut faces: Vec<Vec<u32>> = Vec::with_capacity(sf.len() * 4);
        for (fi, f) in sf.iter().enumerate() {
            let ms = &face_mids[fi];
            if f.len() == 4 {
                let (a, b, c, d) = (f[0], f[1], f[2], f[3]);
                let (mab, mbc, mcd, mda) = (ms[0], ms[1], ms[2], ms[3]);
                let ctr = centres[fi].unwrap();
                faces.push(vec![a, mab, ctr, mda]);
                faces.push(vec![mab, b, mbc, ctr]);
                faces.push(vec![ctr, mbc, c, mcd]);
                faces.push(vec![mda, ctr, mcd, d]);
            } else {
                let (a, b, c) = (f[0], f[1], f[2]);
                let (mab, mbc, mca) = (ms[0], ms[1], ms[2]);
                faces.push(vec![a, mab, mca]);
                faces.push(vec![mab, b, mbc]);
                faces.push(vec![mca, mbc, c]);
                faces.push(vec![mab, mbc, mca]);
            }
        }
        let accs = section_accs(&pos, &faces, &uv, &mask, &bones, &weights);
        self.levels.push(StoredLevel { positions: pos, faces, uv, mask,
            skin_bones: bones, skin_weights: weights, seams: Vec::new(), accs });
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
    /// Vertex normals (derived cache, area-weighted, face-index
    /// order — the mesh.repair.fix_normals recomputation target).
    pub fn vertex_normals(&self) -> &[[f32; 3]] {
        &self.normals
    }
    /// Recompute derived caches + full digest from content
    /// (topology/whole-document commands; digest equivalence is
    /// by construction on this path).
    pub fn rebuild_all(&mut self) {
        self.build_caches();
        self.refresh_digest();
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

/// Step 3 bounded repair set (SPEC SS6 — the list is closed).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RepairCommand {
    MergeDuplicates { epsilon: f32 },
    Weld { epsilon: f32 },
    FillHoles { max_loop: usize },
    RemoveDegenerate { epsilon: f32 },
    FixNormals,
    MakeManifold,
}
impl RepairCommand {
    pub fn name(&self) -> &'static str {
        match self {
            RepairCommand::MergeDuplicates { .. } => "mesh.repair.merge_duplicates",
            RepairCommand::Weld { .. } => "mesh.repair.weld",
            RepairCommand::FillHoles { .. } => "mesh.repair.fill_holes",
            RepairCommand::RemoveDegenerate { .. } => "mesh.repair.remove_degenerate",
            RepairCommand::FixNormals => "mesh.repair.fix_normals",
            RepairCommand::MakeManifold => "mesh.repair.make_manifold",
        }
    }
}

/// Step 3 retopo commands (SPEC SS5).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RetopoCommand {
    Begin { source_name: String },
    Project,
    QuadPatch { seed: [f32; 3], rows: u32, cols: u32, span_u: f32, span_v: f32 },
    QuadExtend { rows: u32 },
    Relax { iterations: u32 },
    /// Commit the session target. `max_verts` is the
    /// payload's vertex budget: None resolves to the
    /// head cap (step3::HEAD_MAX_VERTS, 8,000); a body
    /// payload names the SS7 band ceiling instead
    /// (torogao's Commit payload is the parity shape).
    Commit { max_verts: Option<usize> },
}
impl RetopoCommand {
    pub fn name(&self) -> &'static str {
        match self {
            RetopoCommand::Begin { .. } => "mesh.retopo.begin",
            RetopoCommand::Project => "mesh.retopo.project",
            RetopoCommand::QuadPatch { .. } => "mesh.retopo.quad_patch",
            RetopoCommand::QuadExtend { .. } => "mesh.retopo.quad_extend",
            RetopoCommand::Relax { .. } => "mesh.retopo.relax",
            RetopoCommand::Commit { .. } => "mesh.retopo.commit",
        }
    }
}

/// Step 3 UV commands (SPEC SS6). Repair defect classes are
/// named strings: "flipped" | "overlap" | "out_of_range";
/// overlap_groups lists face-index groups allowed to overlap.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UvCommand {
    SeamMark { edges: Vec<[u32; 2]> },
    SeamClear { edges: Vec<[u32; 2]>, all: bool },
    Unwrap { iterations: u32 },
    Pack { margin: f32, target_resolution: u32 },
    PackRegions { margin: f32, target_resolution: u32, face_regions: Vec<usize>,
        /// Multi-atlas allocation (Owner ruling
        /// 2026-12-27): when both are handed, each
        /// region is allocated as many atlases as its
        /// surface requires at this density target
        /// (px/mm at the handed millimetre scale);
        /// when neither is, one atlas per region.
        #[serde(default)] atlas_target_px_per_mm: Option<f32>,
        #[serde(default)] atlas_mm_per_unit: Option<f32> },
    Repair { defects: Vec<String>, overlap_groups: Vec<Vec<u32>> },
}
impl UvCommand {
    pub fn name(&self) -> &'static str {
        match self {
            UvCommand::SeamMark { .. } => "mesh.uv.seam_mark",
            UvCommand::SeamClear { .. } => "mesh.uv.seam_clear",
            UvCommand::Unwrap { .. } => "mesh.uv.unwrap",
            UvCommand::Pack { .. } => "mesh.uv.pack",
            UvCommand::PackRegions { .. } => "mesh.uv.pack_regions",
            UvCommand::Repair { .. } => "mesh.uv.repair",
        }
    }
}

/// An open retopo session (SPEC SS5): a named source mesh and
/// the target document being built against it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RetopoSession {
    pub source_name: String,
    pub source: MeshDoc,
    pub target: MeshDoc,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MeshCommand {
    Sculpt(Stroke),
    SetLevel(u8),
    Repair(RepairCommand),
    Retopo(RetopoCommand),
    Uv(UvCommand),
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
    /// Level the stroke applied at (Step 2): undo restores
    /// exactly this level's buffer; other levels are disjoint.
    pub level: u8,
    pub touched: Vec<(u32, [f32; 3], f32)>,
}
impl DeltaRecord {
    /// Serialised-size proxy: 4 (index) + 12 (position) + 4 (mask)
    /// bytes per touched vertex, plus the stroke's own size.
    pub fn delta_bytes(&self) -> usize {
        self.touched.len() * 20
    }
}

/// Delta record for Step 3 commands (SS2.2.1): the before-image
/// of exactly the sections the command touches. Topology and
/// whole-document commands snapshot the document section set;
/// UV-only commands record per-vertex UV before-images; seam
/// commands record the seam list; retopo commands record the
/// session. Redo re-executes the pure command from its data.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GenericDelta {
    pub cmd: MeshCommand,
    pub before_doc: Option<Box<MeshDoc>>,
    pub before_uv: Option<Vec<(u32, [f32; 2])>>,
    pub before_seams: Option<Vec<[u32; 2]>>,
    pub before_retopo: Option<Option<Box<RetopoSession>>>,
}
impl GenericDelta {
    pub fn new(cmd: MeshCommand) -> Self {
        GenericDelta { cmd, before_doc: None, before_uv: None,
            before_seams: None, before_retopo: None }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UndoEntry {
    Stroke(DeltaRecord),
    Generic(GenericDelta),
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum RedoEntry {
    Stroke(Stroke),
    Generic(MeshCommand),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MeshEditor {
    pub doc: MeshDoc,
    // Undo/redo stacks ARE serialised: the state file is the
    // cross-process continuity route (a second process resumes
    // and undoes the first's strokes).
    undo: Vec<UndoEntry>,
    redo: Vec<RedoEntry>,
    /// Step 3: the open retopo session, if any (serialised for
    /// the same cross-process continuity).
    #[serde(default)]
    pub retopo: Option<Box<RetopoSession>>,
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
            retopo: None,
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
            MeshCommand::SetLevel(lvl) => self.apply_set_level(*lvl),
            MeshCommand::Undo => self.apply_undo(),
            MeshCommand::Redo => self.apply_redo(),
            MeshCommand::Sculpt(stroke) => {
                let rec = self.apply_stroke(stroke)?;
                self.last_delta_bytes = rec.delta_bytes();
                self.last_touched = rec.touched.len();
                if self.undo.len() >= MAX_UNDO {
                    self.undo.remove(0);
                }
                self.undo.push(UndoEntry::Stroke(rec));
                self.redo.clear();
                self.op_log.push(stroke.tool.name().to_string());
                Ok(self.doc.hash())
            }
            MeshCommand::Repair(rc) => {
                let name = rc.name();
                let d = crate::step3::apply_repair(self, rc)?;
                self.push_generic(d);
                self.op_log.push(name.to_string());
                Ok(self.doc.hash())
            }
            MeshCommand::Retopo(rc) => {
                let name = rc.name();
                let d = crate::step3::apply_retopo(self, rc)?;
                self.push_generic(d);
                self.op_log.push(name.to_string());
                Ok(self.doc.hash())
            }
            MeshCommand::Uv(uc) => {
                let name = uc.name();
                let d = crate::step3::apply_uv(self, uc)?;
                self.push_generic(d);
                self.op_log.push(name.to_string());
                Ok(self.doc.hash())
            }
        }
    }
    fn apply_set_level(&mut self, lvl: u8) -> Result<String, String> {
        if lvl > MAX_LEVEL {
            return Err(format!(
                "SetLevelExceedsBound: level {lvl} exceeds bound {MAX_LEVEL}"));
        }
        let count = self.doc.level_count();
        if (lvl as usize) > count {
            return Err(format!(
                "SetLevelUnbuilt: level {lvl} — next buildable level is {count}"));
        }
        if (lvl as usize) == count {
            self.doc.build_next_level();
        }
        self.doc.switch_to(lvl as usize);
        self.op_log.push("mesh.sculpt.set_level".into());
        Ok(self.doc.hash())
    }
    fn push_generic(&mut self, d: GenericDelta) {
        if self.undo.len() >= MAX_UNDO {
            self.undo.remove(0);
        }
        self.undo.push(UndoEntry::Generic(d));
        self.redo.clear();
    }
    fn apply_undo(&mut self) -> Result<String, String> {
        let entry = self.undo.pop().ok_or("MeshNothingToUndo")?;
        let rec = match entry {
            UndoEntry::Generic(d) => {
                let cmd = d.cmd.clone();
                if let Some(doc) = d.before_doc {
                    self.doc = *doc;
                }
                if let Some(uvs) = d.before_uv {
                    for (v, old) in uvs {
                        self.doc.uv[v as usize] = old;
                    }
                }
                if let Some(seams) = d.before_seams {
                    self.doc.seams = seams;
                }
                if let Some(sess) = d.before_retopo {
                    self.retopo = sess;
                }
                self.doc.build_caches();
                self.doc.refresh_digest();
                self.redo.push(RedoEntry::Generic(cmd));
                self.op_log.push("mesh.undo".into());
                return Ok(self.doc.hash());
            }
            UndoEntry::Stroke(rec) => rec,
        };
        // Undo restores the record's own level (disjoint buffers:
        // strokes at other levels are untouched by construction).
        if (rec.level as usize) != self.doc.active_level {
            self.doc.switch_to(rec.level as usize);
        }
        for &(v, old_pos, old_mask) in &rec.touched {
            let cur = self.doc.positions[v as usize];
            self.update_entry(v as usize, old_pos, old_mask);
            self.doc.grid_move(v, cur, old_pos);
        }
        self.refresh_normals_around(&rec.touched.iter().map(|t| t.0).collect::<Vec<_>>());
        self.redo.push(RedoEntry::Stroke(rec.stroke));
        self.op_log.push("mesh.undo".into());
        Ok(self.doc.hash())
    }
    fn apply_redo(&mut self) -> Result<String, String> {
        let entry = self.redo.pop().ok_or("MeshNothingToRedo")?;
        match entry {
            RedoEntry::Generic(cmd) => {
                // Redo re-executes the pure command from its data.
                let d = match &cmd {
                    MeshCommand::Repair(rc) => crate::step3::apply_repair(self, rc)?,
                    MeshCommand::Retopo(rc) => crate::step3::apply_retopo(self, rc)?,
                    MeshCommand::Uv(uc) => crate::step3::apply_uv(self, uc)?,
                    _ => return Err("MeshBadRedoEntry".into()),
                };
                let name = match &cmd {
                    MeshCommand::Repair(rc) => rc.name(),
                    MeshCommand::Retopo(rc) => rc.name(),
                    MeshCommand::Uv(uc) => uc.name(),
                    _ => unreachable!(),
                };
                if self.undo.len() >= MAX_UNDO {
                    self.undo.remove(0);
                }
                self.undo.push(UndoEntry::Generic(d));
                self.op_log.push(name.to_string());
                self.op_log.push("mesh.redo".into());
                Ok(self.doc.hash())
            }
            RedoEntry::Stroke(stroke) => {
                // Redo re-executes the pure command from its data (SS2.2.1).
                let rec = self.apply_stroke(&stroke)?;
                if self.undo.len() >= MAX_UNDO {
                    self.undo.remove(0);
                }
                self.undo.push(UndoEntry::Stroke(rec));
                self.op_log.push("mesh.redo".into());
                Ok(self.doc.hash())
            }
        }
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
        let combined = self.doc.compose_hash(&self.doc.digest.clone());
        self.doc.digest.hash = combined;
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
        if (stroke.level as usize) >= self.doc.level_count() {
            return Err(format!(
                "StrokeUnbuiltLevel: level {} has not been built ({} level(s) exist; build it with mesh.sculpt.set_level)",
                stroke.level,
                self.doc.level_count()
            ));
        }
        if (stroke.level as usize) != self.doc.active_level {
            self.doc.switch_to(stroke.level as usize);
        }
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
            // SS3.6 anchors per path: MirrorX appends a mirrored
            // PATH (SS3.1 mirrored application), so the touched set
            // gathers around EACH path's own first sample.
            let (r, _) = eff(0, &samples[0]);
            let n = n_samples.max(1);
            let n_paths = samples.len() / n;
            for p in 0..n_paths {
                let anchor = samples[p * n].pos;
                for v in self.doc.grid_candidates(anchor, r) {
                    if dist(self.doc.positions[v as usize], anchor) < r {
                        touched.push(v);
                    }
                }
            }
            touched.sort_unstable();
            touched.dedup();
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
                    // SS3.6 per path: each path (the recorded one,
                    // plus its MirrorX mirror, SS3.1) anchors at its
                    // own first sample and drags by its own
                    // cumulative delta. Reading first/last across
                    // the concatenated list drags by
                    // mirror(last) - first: a leap across the mirror
                    // plane (item-10 defect, cured here).
                    let n = n_samples.max(1);
                    let n_paths = samples.len() / n;
                    for p in 0..n_paths {
                        let first = samples[p * n];
                        let last = samples[p * n + n - 1];
                        let cum = sub(last.pos, first.pos);
                        let (r, _) = eff(0, &first);
                        let w = falloff(stroke.falloff, dist(pos, first.pos), r) * (1.0 - mask_v);
                        disp = [
                            disp[0] + cum[0] * w,
                            disp[1] + cum[1] * w,
                            disp[2] + cum[2] * w,
                        ];
                    }
                }
                Tool::Pinch => {
                    // SS3.7 per path: the polyline is ONE path —
                    // the recorded samples, plus (MirrorX, SS3.1) a
                    // second, mirrored path. Closest point and the
                    // first-in-radius sample are per path, never
                    // across the mirror join (item-10 defect, cured
                    // here).
                    let n = n_samples.max(1);
                    let n_paths = samples.len() / n;
                    for p in 0..n_paths {
                        let path = &samples[p * n..(p + 1) * n];
                        // Closest point on this path's polyline
                        // (pre-stroke).
                        let mut best = path[0].pos;
                        let mut best_d = f32::MAX;
                        for wseg in path.windows(2) {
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
                        if path.len() == 1 {
                            best = path[0].pos;
                            best_d = dist(pos, best);
                        }
                        for (k, s) in path.iter().enumerate() {
                            let (r, st) = eff(p * n + k, s);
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
            level: stroke.level,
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
            "mesh verts={} faces={} levels={} active={} hash={}",
            self.doc.vertex_count(),
            self.doc.faces.len(),
            self.doc.level_count(),
            self.doc.active_level,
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
