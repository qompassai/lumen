//! The native export stage (G-DET-1R follow-on, 2026-12-29): a
//! pre-export mesh becomes the GLB the executor's Blender 5.0.1
//! exporter would write for it, byte for byte, for the restricted
//! shape the executor produces — one mesh object, POSITION +
//! NORMAL, an optional TEXCOORD_0, no materials, no skins.
//!
//! This is lumen's own authoring of the stage, written against
//! the measured exporter behaviour the GN programme established
//! (the torogao tree carries the sibling stage under the
//! engine-separation doctrine: equivalent tooling in both
//! engines, each in its own tree, no shared code). The gate is
//! the export differential: the same pre-export mesh inputs must
//! produce the same GLB bytes in both trees, and the captured
//! corpus of record must reproduce its ground-truth GLBs exactly.
//!
//! The stage has three parts:
//!   * tessellation — polygons become loop triangles: the direct
//!     quad split with its first-third flip test, and for n >= 5
//!     the polyfill ear-cut with its sweep and convex-skip
//!     semantics, over a float32 Newell projection;
//!   * the gather — corner normals rounded to 4 decimal digits
//!     and renormalised, positions and normals converted
//!     (x, z, -y), dots deduplicated on (vertex index, normal
//!     bits, uv bits) in sorted order;
//!   * the container — the exporter's JSON layout and number
//!     formatting, the binary chunk, and the padding rules.
//!
//! Every float expression below is written in the exporter's
//! own evaluation order; byte identity lives in that order, and
//! the differential is the proof it was kept.

/// A pre-export mesh, in the executor's own array shapes: vertex
/// positions, per-poly (loop_start, loop_total), the vertex index
/// of every loop, and the corner normal of every loop.
pub struct ExportMesh {
    pub verts: Vec<[f32; 3]>,
    pub polys: Vec<(u32, u32)>,
    pub loops: Vec<u32>,
    pub corner_normals: Vec<[f32; 3]>,
    /// Per-loop UVs of the active UV layer, when the mesh has
    /// one (the exporter then emits TEXCOORD_0 and the UV enters
    /// the dot key).
    pub uvs: Option<Vec<[f32; 2]>>,
}

/// Exports `mesh` as the GLB the executor's exporter would write
/// for a single result object. `object_name` is the object's name
/// (the glTF node name); `mesh_name` is the mesh data block's
/// name (the glTF mesh name) — the two differ whenever evaluation
/// created several same-named data blocks and the exporter
/// uniquified the later ones.
pub fn export_glb(
    mesh: &ExportMesh,
    object_name: &str,
    mesh_name: &str,
) -> Result<Vec<u8>, String> {
    if mesh.loops.len() != mesh.corner_normals.len() {
        return Err("loops/corner_normals length mismatch".into());
    }
    if let Some(uvs) = &mesh.uvs {
        if uvs.len() != mesh.loops.len() {
            return Err("loops/uvs length mismatch".into());
        }
    }
    let loop_tris = tessellate(mesh);
    let gathered = gather(mesh, &loop_tris);
    Ok(write_glb(
        &gathered.positions,
        &gathered.normals,
        gathered.uvs.as_deref(),
        &gathered.indices,
        object_name,
        mesh_name,
    ))
}

// ---------------------------------------------------------------- tessellation

/// Loop triangles for every poly, in poly order: each entry is
/// three loop indices (positions in `mesh.loops`).
fn tessellate(mesh: &ExportMesh) -> Vec<[u32; 3]> {
    let mut out = Vec::new();
    for &(start, total) in &mesh.polys {
        let s = start as usize;
        let ring: Vec<u32> = mesh.loops[s..s + total as usize].to_vec();
        let pts: Vec<[f32; 3]> = ring.iter().map(|&v| mesh.verts[v as usize]).collect();
        for t in triangulate_poly(&pts) {
            out.push([start + t[0], start + t[1], start + t[2]]);
        }
    }
    out
}

/// Triangulates one polygon (its vertices in ring order) into
/// triangles of local ring indices, the way the exporter's mesh
/// tessellation does.
fn triangulate_poly(pts: &[[f32; 3]]) -> Vec<[u32; 3]> {
    match pts.len() {
        0..=2 => Vec::new(),
        3 => vec![[0, 1, 2]],
        4 => {
            if quad_flip(pts) {
                vec![[0, 1, 3], [1, 2, 3]]
            } else {
                vec![[0, 1, 2], [0, 2, 3]]
            }
        }
        _ => polyfill(&project(pts)),
    }
}

/// The quad split test: the (0,2) diagonal flips to (1,3) iff the
/// two half-cross-products at vertex 0 agree in sign (float32
/// arithmetic, the exporter's evaluation order).
fn quad_flip(p: &[[f32; 3]]) -> bool {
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
    let d12 = sub(p[1], p[0]);
    let d13 = sub(p[2], p[0]);
    let d14 = sub(p[3], p[0]);
    let ca = cross(d12, d13);
    let cb = cross(d14, d13);
    (ca[0] * cb[0] + ca[1] * cb[1]) + ca[2] * cb[2] > 0.0
}

/// Projects a polygon to 2D: the float32 Newell normal, then the
/// dominant-axis orthonormal basis of the negated normal.
fn project(pts: &[[f32; 3]]) -> Vec<[f32; 2]> {
    let n = pts.len();
    let mut nrm = [0.0f32; 3];
    let mut prev = pts[n - 1];
    for cur in pts {
        nrm[0] += (prev[1] - cur[1]) * (prev[2] + cur[2]);
        nrm[1] += (prev[2] - cur[2]) * (prev[0] + cur[0]);
        nrm[2] += (prev[0] - cur[0]) * (prev[1] + cur[1]);
        prev = *cur;
    }
    let len_sq = (nrm[0] * nrm[0] + nrm[1] * nrm[1]) + nrm[2] * nrm[2];
    let normal = if len_sq > 1.0e-35 {
        let s = 1.0 / len_sq.sqrt();
        [nrm[0] * s, nrm[1] * s, nrm[2] * s]
    } else {
        [0.0, 0.0, 1.0]
    };
    let m2 = [-normal[0], -normal[1], -normal[2]];
    let f = m2[0] * m2[0] + m2[1] * m2[1];
    let (n1, n2) = if f > f32::EPSILON {
        let d = 1.0 / f.sqrt();
        let n1 = [m2[1] * d, -m2[0] * d, 0.0];
        let n2 = [-m2[2] * n1[1], m2[2] * n1[0], m2[0] * n1[1] - m2[1] * n1[0]];
        (n1, n2)
    } else {
        (
            [if m2[2] < 0.0 { -1.0 } else { 1.0 }, 0.0, 0.0],
            [0.0, 1.0, 0.0],
        )
    };
    pts.iter()
        .map(|p| {
            [
                (n1[0] * p[0] + n1[1] * p[1]) + n1[2] * p[2],
                (n2[0] * p[0] + n2[1] * p[1]) + n2[2] * p[2],
            ]
        })
        .collect()
}

const CONVEX: i8 = 1;
const TANGENTIAL: i8 = 0;
const CONCAVE: i8 = -1;

/// The signed span test: the sign of the doubled signed area of
/// (a, b, c), in the exporter's evaluation order (float32).
fn span_sign(a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> i8 {
    let d2 = [b[0] - c[0], b[1] - c[1]];
    let d3 = [a[0] - c[0], a[1] - c[1]];
    let val = d2[0] * d3[1] - d3[0] * d2[1];
    if val > 0.0 {
        CONVEX
    } else if val == 0.0 {
        TANGENTIAL
    } else {
        CONCAVE
    }
}

/// The ear-cut sweep state: the ring as a doubly linked list,
/// each vertex's span sign, and the in-tree set of non-convex
/// vertices the ear test must keep out of a candidate ear.
struct Polyfill<'a> {
    coords: &'a [[f32; 2]],
    next: Vec<usize>,
    prev: Vec<usize>,
    sign: Vec<i8>,
    in_tree: Vec<bool>,
    concave: i32,
    head: usize,
}

impl<'a> Polyfill<'a> {
    fn new(coords: &'a [[f32; 2]]) -> Self {
        let n = coords.len();
        let mut pf = Polyfill {
            coords,
            next: (0..n).map(|i| (i + 1) % n).collect(),
            prev: (0..n).map(|i| (i + n - 1) % n).collect(),
            sign: vec![0; n],
            in_tree: vec![false; n],
            concave: 0,
            head: 0,
        };
        for i in 0..n {
            pf.sign[i] = pf.vertex_sign(i);
            if pf.sign[i] != CONVEX {
                pf.concave += 1;
                pf.in_tree[i] = true;
            }
        }
        pf
    }

    fn vertex_sign(&self, i: usize) -> i8 {
        span_sign(
            self.coords[self.prev[i]],
            self.coords[i],
            self.coords[self.next[i]],
        )
    }

    fn ear_test(&self, tip: usize, sign_accept: i8) -> bool {
        if self.concave == 0 {
            return true;
        }
        if self.sign[tip] != sign_accept {
            return false;
        }
        let prv = self.prev[tip];
        let nxt = self.next[tip];
        for m in 0..self.coords.len() {
            if !self.in_tree[m] || m == prv || m == tip || m == nxt {
                continue;
            }
            let p = self.coords[m];
            let s1 = span_sign(p, self.coords[tip], self.coords[nxt]);
            let s2 = span_sign(self.coords[prv], p, self.coords[nxt]);
            let s3 = span_sign(self.coords[prv], self.coords[tip], p);
            if s1 != CONCAVE && s2 != CONCAVE && s3 != CONCAVE {
                return false;
            }
        }
        true
    }

    fn find_ear(&self, start: usize, reverse: bool, sign_accept: i8, num: usize) -> Option<usize> {
        let mut cur = start;
        for _ in 0..num {
            if self.ear_test(cur, sign_accept) {
                return Some(cur);
            }
            cur = if reverse {
                self.prev[cur]
            } else {
                self.next[cur]
            };
        }
        None
    }

    fn desperate(&self, start: usize, num: usize) -> usize {
        let mut cur = start;
        for _ in 0..num {
            if self.sign[cur] != CONCAVE {
                return cur;
            }
            cur = self.next[cur];
        }
        start
    }

    /// Cuts the ear at `tip`; returns the emitted triangle and
    /// updates the sweep state (`ear_init`, `reverse`) under the
    /// exporter's rules: a convex vertex's sign is never
    /// recalculated, and the sweep restarts two steps past the
    /// cut, stepping once more (and flipping direction) when it
    /// lands on a non-convex vertex.
    fn cut(&mut self, tip: usize, reverse: &mut bool, ear_init: &mut usize) -> [u32; 3] {
        let tp = self.prev[tip];
        let tn = self.next[tip];
        let tri = [tp as u32, tip as u32, tn as u32];
        self.next[tp] = tn;
        self.prev[tn] = tp;
        if tip == self.head {
            self.head = tn;
        }
        let cand = if *reverse {
            self.prev[tp]
        } else {
            self.next[tn]
        };
        if self.sign[tip] != CONVEX {
            self.concave -= 1;
            self.in_tree[tip] = false;
        }
        for w in [tp, tn] {
            if self.sign[w] != CONVEX {
                let s = self.vertex_sign(w);
                if s == CONVEX {
                    self.concave -= 1;
                    self.in_tree[w] = false;
                }
                self.sign[w] = s;
            }
        }
        let mut cand = cand;
        if self.sign[cand] != CONVEX {
            cand = if *reverse {
                self.prev[cand]
            } else {
                self.next[cand]
            };
            *reverse = !*reverse;
        }
        *ear_init = cand;
        tri
    }
}

/// The ear-cut triangulation for n >= 5: two find passes (convex,
/// then tangential) per cut, and a forward desperate scan when
/// both fail.
fn polyfill(coords: &[[f32; 2]]) -> Vec<[u32; 3]> {
    let n = coords.len();
    let mut pf = Polyfill::new(coords);
    let mut tris = Vec::with_capacity(n - 2);
    let mut reverse = false;
    let mut ear_init = 0usize;
    let mut num = n;
    while num > 3 {
        let tip = pf
            .find_ear(ear_init, reverse, CONVEX, num)
            .or_else(|| pf.find_ear(ear_init, reverse, TANGENTIAL, num))
            .unwrap_or_else(|| pf.desperate(ear_init, num));
        tris.push(pf.cut(tip, &mut reverse, &mut ear_init));
        num -= 1;
    }
    let h = pf.head;
    tris.push([h as u32, pf.next[h] as u32, pf.next[pf.next[h]] as u32]);
    tris
}

// ---------------------------------------------------------------- gather

/// The gathered export arrays: unique-dot positions and normals,
/// the per-dot UVs when a layer exists, and the dot index buffer.
struct Gathered {
    positions: Vec<[f32; 3]>,
    normals: Vec<[f32; 3]>,
    uvs: Option<Vec<[f32; 2]>>,
    indices: Vec<u32>,
}

/// The exporter's gather: dedupe (vertex, rounded-renormalised-
/// converted normal, uv) dots in sorted key order; positions are
/// the converted verts of the surviving dots; indices address
/// dots.
fn gather(mesh: &ExportMesh, loop_tris: &[[u32; 3]]) -> Gathered {
    // Corner normals: round to 4 decimal digits (half-even,
    // float32), renormalise where the norm is nonzero, map
    // -0.0 to 0.0, then convert (x, z, -y).
    let cn: Vec<[f32; 3]> = mesh
        .corner_normals
        .iter()
        .map(|c| {
            let mut r = [
                (c[0] * 10000.0).round_ties_even() / 10000.0,
                (c[1] * 10000.0).round_ties_even() / 10000.0,
                (c[2] * 10000.0).round_ties_even() / 10000.0,
            ];
            let norm = ((r[0] * r[0] + r[1] * r[1]) + r[2] * r[2]).sqrt();
            if norm != 0.0 {
                r = [r[0] / norm, r[1] / norm, r[2] / norm];
            }
            for v in r.iter_mut() {
                if *v == 0.0 {
                    *v = 0.0;
                }
            }
            let out = [r[0], r[2], -r[1]];
            [
                if out[0] == 0.0 { 0.0 } else { out[0] },
                if out[1] == 0.0 { 0.0 } else { out[1] },
                if out[2] == 0.0 { 0.0 } else { out[2] },
            ]
        })
        .collect();
    // UVs: the exporter flips V (glTF's origin is top-left).
    let uv_conv: Option<Vec<[f32; 2]>> = mesh
        .uvs
        .as_ref()
        .map(|uvs| uvs.iter().map(|u| [u[0], 1.0 - u[1]]).collect());
    // Dots in triangle-corner order, keyed for the sorted dedup.
    // The key is (vertex, normal bits, uv bits); the uv words are
    // zero without a layer.
    type DotKey = (u32, u32, u32, u32, u32, u32);
    let total = loop_tris.len() * 3;
    let mut keys: Vec<DotKey> = Vec::with_capacity(total);
    for tri in loop_tris {
        for &l in tri {
            let v = mesh.loops[l as usize];
            let n = cn[l as usize];
            let (u0, u1) = match &uv_conv {
                Some(uvs) => (uvs[l as usize][0].to_bits(), uvs[l as usize][1].to_bits()),
                None => (0, 0),
            };
            keys.push((v, n[0].to_bits(), n[1].to_bits(), n[2].to_bits(), u0, u1));
        }
    }
    let mut uniq = keys.clone();
    uniq.sort_unstable();
    uniq.dedup();
    let indices: Vec<u32> = keys
        .iter()
        .map(|k| uniq.binary_search(k).expect("key in uniq") as u32)
        .collect();
    let positions: Vec<[f32; 3]> = uniq
        .iter()
        .map(|k| {
            let v = mesh.verts[k.0 as usize];
            [v[0], v[2], -v[1]]
        })
        .collect();
    let normals: Vec<[f32; 3]> = uniq
        .iter()
        .map(|k| {
            [
                f32::from_bits(k.1),
                f32::from_bits(k.2),
                f32::from_bits(k.3),
            ]
        })
        .collect();
    let uvs: Option<Vec<[f32; 2]>> = uv_conv.as_ref().map(|_| {
        uniq.iter()
            .map(|k| [f32::from_bits(k.4), f32::from_bits(k.5)])
            .collect()
    });
    Gathered {
        positions,
        normals,
        uvs,
        indices,
    }
}

// ---------------------------------------------------------------- GLB writer

/// The exporter's float formatting for accessor min/max: the
/// shortest round-trip decimal of the float64 promotion of the
/// float32 value, in exponent form only outside [1e-4, 1e16).
fn fmt_f64(v: f64) -> String {
    if v == 0.0 {
        return "0".into();
    }
    let a = v.abs();
    if a < 1e-4 || a >= 1e16 {
        // std::to_chars-style general format: the shortest
        // mantissa via {:e}, re-rendered with a signed two-digit
        // exponent.
        let e = format!("{v:e}");
        let (mant, exp) = e.split_once('e').expect("exp form");
        let exp: i32 = exp.parse().expect("exp value");
        let mant = mant.trim_end_matches('0').trim_end_matches('.');
        return format!("{mant}e{exp:+03}");
    }
    format!("{v}")
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out
}

fn write_glb(
    pos: &[[f32; 3]],
    nrm: &[[f32; 3]],
    uv: Option<&[[f32; 2]]>,
    idx: &[u32],
    object_name: &str,
    mesh_name: &str,
) -> Vec<u8> {
    let mut bin: Vec<u8> = Vec::new();
    for v in pos {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let pos_len = bin.len();
    for v in nrm {
        for c in v {
            bin.extend_from_slice(&c.to_le_bytes());
        }
    }
    let nrm_len = bin.len() - pos_len;
    let uv_len = match uv {
        Some(uvs) => {
            for v in uvs {
                for c in v {
                    bin.extend_from_slice(&c.to_le_bytes());
                }
            }
            bin.len() - pos_len - nrm_len
        }
        None => 0,
    };
    let idx_off = bin.len();
    let wide = pos.len() > 65536;
    if wide {
        for i in idx {
            bin.extend_from_slice(&i.to_le_bytes());
        }
    } else {
        for i in idx {
            bin.extend_from_slice(&(*i as u16).to_le_bytes());
        }
    }
    let idx_len = bin.len() - idx_off;
    let (mut min, mut max) = ([f32::INFINITY; 3], [f32::NEG_INFINITY; 3]);
    for v in pos {
        for a in 0..3 {
            min[a] = min[a].min(v[a]);
            max[a] = max[a].max(v[a]);
        }
    }
    let f3 = |a: [f32; 3]| {
        format!(
            "[{},{},{}]",
            fmt_f64(a[0] as f64),
            fmt_f64(a[1] as f64),
            fmt_f64(a[2] as f64)
        )
    };
    let name = json_escape(object_name);
    let mesh_name = json_escape(mesh_name);
    let (attrs, uv_acc, uv_view, idx_acc) = match uv {
        Some(_) => (
            "\"POSITION\":0,\"NORMAL\":1,\"TEXCOORD_0\":2",
            format!(
                ",{{\"bufferView\":2,\"componentType\":5126,\"count\":{},\"type\":\"VEC2\"}}",
                pos.len()
            ),
            format!(
                ",{{\"buffer\":0,\"byteLength\":{uv_len},\"byteOffset\":{},\"target\":34962}}",
                pos_len + nrm_len
            ),
            3,
        ),
        None => (
            "\"POSITION\":0,\"NORMAL\":1",
            String::new(),
            String::new(),
            2,
        ),
    };
    let json = format!(
        "{{\"asset\":{{\"generator\":\"Khronos glTF Blender I/O v5.0.21\",\"version\":\"2.0\"}},\
         \"scene\":0,\"scenes\":[{{\"name\":\"Scene\",\"nodes\":[0]}}],\
         \"nodes\":[{{\"mesh\":0,\"name\":\"{name}\"}}],\
         \"meshes\":[{{\"name\":\"{mesh_name}\",\"primitives\":[{{\"attributes\":{{{attrs}}},\"indices\":{idx_acc}}}]}}],\
         \"accessors\":[{{\"bufferView\":0,\"componentType\":5126,\"count\":{},\"max\":{},\"min\":{},\"type\":\"VEC3\"}},\
         {{\"bufferView\":1,\"componentType\":5126,\"count\":{},\"type\":\"VEC3\"}}{uv_acc},\
         {{\"bufferView\":{idx_acc},\"componentType\":{},\"count\":{},\"type\":\"SCALAR\"}}],\
         \"bufferViews\":[{{\"buffer\":0,\"byteLength\":{pos_len},\"byteOffset\":0,\"target\":34962}},\
         {{\"buffer\":0,\"byteLength\":{nrm_len},\"byteOffset\":{pos_len},\"target\":34962}}{uv_view},\
         {{\"buffer\":0,\"byteLength\":{idx_len},\"byteOffset\":{idx_off},\"target\":34963}}],\
         \"buffers\":[{{\"byteLength\":{}}}]}}",
        pos.len(),
        f3(max),
        f3(min),
        pos.len(),
        if wide { 5125 } else { 5123 },
        idx.len(),
        bin.len(),
    );
    let mut json_bytes = json.into_bytes();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut out = Vec::with_capacity(total);
    out.extend_from_slice(b"glTF");
    out.extend_from_slice(&2u32.to_le_bytes());
    out.extend_from_slice(&(total as u32).to_le_bytes());
    out.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(b"JSON");
    out.extend_from_slice(&json_bytes);
    out.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    out.extend_from_slice(b"BIN\0");
    out.extend_from_slice(&bin);
    out
}
