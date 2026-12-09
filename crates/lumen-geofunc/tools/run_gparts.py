#!/usr/bin/env python3
"""G-PARTS harness (BUILD-PLAN tranche 4, DESIGN section 10): the
part-preservation gate over the 25 shipped examples plus the estate
fixtures.

Per programme (seed key = its slug):
  * the static census (probe `census`) must match the expectation
    file exactly: part count, root shape, and the preserved /
    consumed / merged / single-mesh tallies. The expectation file is
    verifier-owned; the walk's counts (EXAMPLES.md section 1) ride
    along and must agree with the census except for the two named
    adjudications the file records;
  * two parts-mode runs (probe `run --export parts`) must both
    succeed and produce byte-identical fused GLBs, parts GLBs, and
    ledgers (twin-run determinism);
  * the produced ledger must pass the probe's `ledger-check` against
    its own census, the runtime decomposition report, and the parts
    GLB's actual nodes (ledger accuracy);
  * the section 10.5 cross-check: the merged parts against the fused
    export of the same build — face-count agreement (the runtime's
    extracted total against the fused GLB's counted faces) and
    surface equivalence (quantised vertex-set equality on the parts
    grid, and a symmetric point-to-triangle Chamfer distance in
    canon1 units under the stated tolerance, sampled as the
    publisher's metric samples: 8,192 points per side, seed 0).

Controls, run once after the programmes:
  * negative: a hand-corrupted ledger (one part's fate flipped, one
    part renamed) must FAIL ledger-check;
  * sentinel pair: the two sentinel fixtures carry expectations the
    ledger must meet (one part set that must be preserved, one that
    must not). The harness re-runs its tally comparison against a
    flipped copy of the sentinel expectations and requires the
    comparison to fail — a gate that cannot see the flip is INVALID,
    whatever its other results say.

Usage: run_gparts.py <examples-dir> <fixtures-dir> <probe>
                     <expectations.json> --bridge-flags "<flags>"
Run under a Python with numpy + scipy (the point-to-triangle search
uses scipy's cKDTree).
"""

import hashlib
import os
import json
import struct
import subprocess
import sys
from pathlib import Path

import numpy as np

TOL_CHAMFER = 2e-4
N_SAMPLES = 8192


# ----------------------------------------------------------------------
# GLB reading (the cas_demo/glbtool.py read contract: every mesh node,
# world transforms applied, one triangle soup per node)
# ----------------------------------------------------------------------

_CT = {5120: ("b", 1), 5121: ("B", 1), 5122: ("h", 2), 5123: ("H", 2), 5125: ("I", 4), 5126: ("f", 4)}
_NC = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}


def _chunks(buf):
    magic, version, _ = struct.unpack_from("<4sII", buf, 0)
    if magic != b"glTF" or version != 2:
        raise ValueError("not a GLB 2.0 file")
    off, js, bin_ = 12, None, b""
    while off < len(buf):
        n, kind = struct.unpack_from("<II", buf, off)
        body = buf[off + 8: off + 8 + n]
        if kind == 0x4E4F534A:
            js = json.loads(body)
        elif kind == 0x004E4942:
            bin_ = body
        off += 8 + n
    return js, bin_


def _accessor(js, bin_, i):
    a = js["accessors"][i]
    bv = js["bufferViews"][a["bufferView"]]
    fmt, size = _CT[a["componentType"]]
    nc = _NC[a["type"]]
    start = bv.get("byteOffset", 0) + a.get("byteOffset", 0)
    stride = bv.get("byteStride") or size * nc
    if stride == size * nc:
        arr = np.frombuffer(bin_, dtype="<" + fmt, count=a["count"] * nc, offset=start).reshape(a["count"], nc)
    else:
        raw = np.frombuffer(bin_, dtype=np.uint8, count=(a["count"] - 1) * stride + size * nc, offset=start)
        idx = (np.arange(a["count"])[:, None] * stride + np.arange(size * nc)[None, :]).ravel()
        arr = np.frombuffer(raw[idx].tobytes(), dtype="<" + fmt).reshape(a["count"], nc)
    arr = arr.astype(np.float64) if fmt == "f" else arr.astype(np.int64)
    if a.get("normalized") and fmt != "f":
        arr = arr / float({"B": 255, "H": 65535, "b": 127, "h": 32767}[fmt])
    return arr


def read_glb(path):
    """[(node_name, V float64 (n,3), F int64 (m,3))], node transforms applied."""
    buf = Path(path).read_bytes()
    js, bin_ = _chunks(buf)
    nodes = js.get("nodes", [])

    def local(n):
        if "matrix" in n:
            return np.array(n["matrix"], dtype=np.float64).reshape(4, 4).T
        m = np.eye(4)
        if "scale" in n:
            m = m @ np.diag([*n["scale"], 1.0])
        if "rotation" in n:
            x, y, z, w = n["rotation"]
            r = np.array([[1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
                          [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
                          [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)]])
            rm = np.eye(4)
            rm[:3, :3] = r
            m = rm @ m
        if "translation" in n:
            t = np.eye(4)
            t[:3, 3] = n["translation"]
            m = t @ m
        return m

    out = []

    def walk(i, parent):
        n = nodes[i]
        world = parent @ local(n)
        if "mesh" in n:
            for p in js["meshes"][n["mesh"]]["primitives"]:
                if p.get("mode", 4) != 4:
                    continue
                v = _accessor(js, bin_, p["attributes"]["POSITION"])[:, :3]
                f = (_accessor(js, bin_, p["indices"]).reshape(-1, 3) if "indices" in p
                     else np.arange(len(v), dtype=np.int64).reshape(-1, 3))
                v = v @ world[:3, :3].T + world[:3, 3]
                out.append((n.get("name") or f"node{i}", v, f))
        for c in n.get("children", []):
            walk(c, world)

    roots = js["scenes"][js.get("scene", 0)]["nodes"] if js.get("scenes") else range(len(nodes))
    for r in roots:
        walk(r, np.eye(4))
    return out


def merged(nodes):
    vs, fs, off = [], [], 0
    for _name, v, f in nodes:
        vs.append(v)
        fs.append(f + off)
        off += len(v)
    return np.concatenate(vs), np.concatenate(fs)


# ----------------------------------------------------------------------
# Surface equivalence
# ----------------------------------------------------------------------

def canon1(V):
    lo, hi = V.min(0), V.max(0)
    center = (lo + hi) / 2.0
    scale = max(float(hi[i] - lo[i]) for i in range(3)) or 1.0
    return (V - center) / scale


def sample_surface(V, F, n, seed):
    rng = np.random.default_rng(seed)
    tri = V[F]
    area = 0.5 * np.linalg.norm(np.cross(tri[:, 1] - tri[:, 0], tri[:, 2] - tri[:, 0]), axis=1)
    total = area.sum()
    if total <= 0:
        return V[:1].copy()
    pick = rng.choice(len(F), size=n, p=area / total)
    r1 = rng.random((n, 1))
    r2 = rng.random((n, 1))
    sr1 = np.sqrt(r1)
    a = 1 - sr1
    b = sr1 * (1 - r2)
    c = sr1 * r2
    t = tri[pick]
    return a * t[:, 0] + b * t[:, 1] + c * t[:, 2]


def _tri_dist_vec(P, A, B, C):
    """Vectorised Ericson point-triangle distance over (n,3) arrays."""
    AB, AC, AP = B - A, C - A, P - A
    d1 = np.einsum("ij,ij->i", AB, AP)
    d2 = np.einsum("ij,ij->i", AC, AP)
    BP = P - B
    d3 = np.einsum("ij,ij->i", AB, BP)
    d4 = np.einsum("ij,ij->i", AC, BP)
    CP = P - C
    d5 = np.einsum("ij,ij->i", AB, CP)
    d6 = np.einsum("ij,ij->i", AC, CP)
    vc = d1 * d4 - d3 * d2
    vb = d5 * d2 - d1 * d6
    va = d3 * d6 - d5 * d4

    def safe_div(num, den):
        out = np.zeros_like(num)
        np.divide(num, den, out=out, where=den != 0)
        return out

    t_ab = safe_div(d1, d1 - d3)
    t_ac = safe_div(d2, d2 - d6)
    t_bc = safe_div(d4 - d3, (d4 - d3) + (d5 - d6))
    q_ab = A + AB * t_ab[:, None]
    q_ac = A + AC * t_ac[:, None]
    q_bc = B + (C - B) * t_bc[:, None]
    n = np.cross(AB, AC)
    nn2 = np.einsum("ij,ij->i", n, n)
    # Face projection; degenerate triangles (nn2 == 0) fall through to
    # the edge cases by giving them an infinite face distance below.
    proj = AP - n * safe_div(np.einsum("ij,ij->i", AP, n), nn2)[:, None]
    q_face = A + proj
    conds = [
        (d1 <= 0) & (d2 <= 0),
        (d3 >= 0) & (d4 <= d3),
        (vc <= 0) & (d1 >= 0) & (d3 <= 0),
        (d6 >= 0) & (d5 <= d6),
        (vb <= 0) & (d2 >= 0) & (d6 <= 0),
        (va <= 0) & ((d4 - d3) >= 0) & ((d5 - d6) >= 0),
    ]
    qs = [A, B, q_ab, C, q_ac, q_bc]
    Q = q_face.copy()
    for cond, q in zip(reversed(conds), reversed(qs)):
        Q = np.where(cond[:, None], q, Q)
    # Degenerate triangles: the face projection is undefined; use the
    # nearest of the three edge segments instead.
    deg = nn2 == 0
    if deg.any():
        def seg_dist(Px, A1, B1):
            e = B1 - A1
            ee = np.einsum("ij,ij->i", e, e)
            t = np.clip(safe_div(np.einsum("ij,ij->i", Px - A1, e), ee), 0.0, 1.0)
            return np.linalg.norm(Px - (A1 + e * t[:, None]), axis=1)
        dseg = np.minimum(np.minimum(seg_dist(P[deg], A[deg], B[deg]),
                                     seg_dist(P[deg], B[deg], C[deg])),
                          seg_dist(P[deg], C[deg], A[deg]))
        base = np.linalg.norm(P - Q, axis=1)
        base[deg] = dseg
        return base
    return np.linalg.norm(P - Q, axis=1)


class _BVH:
    """A median-split BVH over a triangle soup, for exact batched
    point-to-surface queries."""

    LEAF = 24

    def __init__(self, V, F):
        self.tri = V[F]
        bmin = self.tri.min(axis=1)
        bmax = self.tri.max(axis=1)
        cent = self.tri.mean(axis=1)
        nmin, nmax, left, right, start, count = [], [], [], [], [], []
        perm = []

        def build(idx):
            nid = len(nmin)
            nmin.append(bmin[idx].min(0))
            nmax.append(bmax[idx].max(0))
            left.append(-1)
            right.append(-1)
            start.append(0)
            count.append(len(idx))
            if len(idx) <= _BVH.LEAF:
                start[nid] = len(perm)
                perm.extend(idx.tolist())
            else:
                c = cent[idx]
                ax = int(np.argmax(c.max(0) - c.min(0)))
                idx = idx[np.argsort(c[:, ax], kind="stable")]
                mid = len(idx) // 2
                left[nid] = build(idx[:mid])
                right[nid] = build(idx[mid:])
            return nid

        build(np.arange(len(F)))
        self.nmin = np.array(nmin)
        self.nmax = np.array(nmax)
        self.left = np.array(left)
        self.right = np.array(right)
        self.start = np.array(start)
        self.count = np.array(count)
        self.perm = np.array(perm, dtype=np.int64)


def point_triangle_distances(P, V, F):
    """Exact point-to-surface distances via BVH traversal: a node's
    AABB distance lower-bounds every triangle inside it, so pruning
    against the running best is exact, never approximate."""
    bvh = _BVH(V, F)
    # Seed the running best with the nearest-vertex distance (an upper
    # bound on the surface distance, exact via cKDTree): with a finite
    # best from the start, AABB pruning bites at every level instead
    # of only after the first leaf is reached.
    from scipy.spatial import cKDTree

    seed, _ = cKDTree(V).query(P)
    best2 = seed * seed
    pi = np.arange(len(P))
    ni = np.zeros(len(P), dtype=np.int64)
    while pi.size:
        d = np.maximum(np.maximum(bvh.nmin[ni] - P[pi], P[pi] - bvh.nmax[ni]), 0.0)
        d2 = np.einsum("ij,ij->i", d, d)
        keep = d2 <= best2[pi] * (1.0 + 1e-9) + 1e-15
        pi, ni = pi[keep], ni[keep]
        if not pi.size:
            break
        is_leaf = bvh.left[ni] < 0
        if is_leaf.any():
            lp, ln = pi[is_leaf], ni[is_leaf]
            cnts, starts = bvh.count[ln], bvh.start[ln]
            # Evaluate in bounded chunks: a leaf step materialises
            # (point, triangle) pairs, capped here at ~4M per chunk.
            done = 0
            while done < len(lp):
                room, take = 1 << 22, 0
                while done + take < len(lp) and room > 0:
                    room -= int(cnts[done + take])
                    take += 1
                take = max(take, 1)
                sl = slice(done, done + take)
                c2, s2 = cnts[sl], starts[sl]
                total = int(c2.sum())
                within = np.arange(total) - np.repeat(np.cumsum(c2) - c2, c2)
                tri_ids = bvh.perm[np.repeat(s2, c2) + within]
                rep = np.repeat(lp[sl], c2)
                t = bvh.tri[tri_ids]
                dist = _tri_dist_vec(P[rep], t[:, 0], t[:, 1], t[:, 2])
                np.minimum.at(best2, rep, dist * dist)
                done += take
        ip, in_ = pi[~is_leaf], ni[~is_leaf]
        pi = np.concatenate([ip, ip])
        ni = np.concatenate([bvh.left[in_], bvh.right[in_]])
    return np.sqrt(best2)


def point_triangle_distances_scalar(P, V, F):
    """The original exhaustive implementation, kept as the self-test
    oracle for the BVH path (run with GF_PARTS_SELFTEST=1)."""
    from scipy.spatial import cKDTree

    tree = cKDTree(V)
    incident = [[] for _ in range(len(V))]
    for ti, f in enumerate(F):
        for v in f:
            incident[v].append(ti)
    tri = V[F]
    edges = np.stack([tri[:, 1] - tri[:, 0], tri[:, 2] - tri[:, 1], tri[:, 0] - tri[:, 2]], axis=1)
    max_edge = float(np.linalg.norm(edges, axis=2).max()) if len(F) else 0.0

    def tri_dist(p, t):
        a, b, c = t
        ab, ac, ap = b - a, c - a, p - a
        d1, d2 = ab @ ap, ac @ ap
        if d1 <= 0 and d2 <= 0:
            return float(np.linalg.norm(ap))
        bp = p - b
        d3, d4 = ab @ bp, ac @ bp
        if d3 >= 0 and d4 <= d3:
            return float(np.linalg.norm(bp))
        vc = d1 * d4 - d3 * d2
        if vc <= 0 and d1 >= 0 and d3 <= 0:
            q = a + ab * (d1 / (d1 - d3))
            return float(np.linalg.norm(p - q))
        cp = p - c
        d5, d6 = ab @ cp, ac @ cp
        if d6 >= 0 and d5 <= d6:
            return float(np.linalg.norm(cp))
        vb = d5 * d2 - d1 * d6
        if vb <= 0 and d2 >= 0 and d6 <= 0:
            q = a + ac * (d2 / (d2 - d6))
            return float(np.linalg.norm(p - q))
        va = d3 * d6 - d5 * d4
        if va <= 0 and (d4 - d3) >= 0 and (d5 - d6) >= 0:
            q = b + (c - b) * ((d4 - d3) / ((d4 - d3) + (d5 - d6)))
            return float(np.linalg.norm(p - q))
        n = np.cross(ab, ac)
        nn = np.linalg.norm(n)
        if nn == 0:
            def seg(p, a, b):
                e = b - a
                t = 0.0 if e @ e == 0 else max(0.0, min(1.0, float((p - a) @ e / (e @ e))))
                return float(np.linalg.norm(p - (a + e * t)))
            return min(seg(p, a, b), seg(p, b, c), seg(p, c, a))
        return float(abs(ap @ n) / nn)

    out = np.empty(len(P))
    k = 8
    while True:
        dists, idx = tree.query(P, k=min(k, len(V)))
        if dists.ndim == 1:
            dists, idx = dists[:, None], idx[:, None]
        best = np.full(len(P), np.inf)
        cand = [set() for _ in range(len(P))]
        for j in range(idx.shape[1]):
            for i in range(len(P)):
                cand[i].update(incident[idx[i, j]])
        for i in range(len(P)):
            for ti in cand[i]:
                d = tri_dist(P[i], tri[ti])
                if d < best[i]:
                    best[i] = d
        kth = dists[:, -1]
        proven = kth > best + max_edge
        if proven.all() or k >= len(V):
            out = best
            break
        k *= 4
    return out


def chamfer(Va, Fa, Vb, Fb):
    a = canon1(Va)
    b = canon1(Vb)
    if os.environ.get("GF_PARTS_SELFTEST"):
        rng = np.random.default_rng(7)
        probe_pts = a[rng.integers(0, len(a), size=min(256, len(a)))]
        fast = point_triangle_distances(probe_pts, b, Fb)
        slow = point_triangle_distances_scalar(probe_pts, b, Fb)
        dev = float(np.max(np.abs(fast - slow))) if len(fast) else 0.0
        if dev > 1e-9:
            raise AssertionError(f"BVH self-test: max deviation {dev:.3e} from the exhaustive oracle")
    # Rebuild faces against the normalised copies (same indexing).
    qa = sample_surface(a, Fa, N_SAMPLES, 0)
    qb = sample_surface(b, Fb, N_SAMPLES, 1)
    d_ab = point_triangle_distances(qa, b, Fb)
    d_ba = point_triangle_distances(qb, a, Fa)
    return float((d_ab.mean() + d_ba.mean()) / 2.0)


def vertex_set_diff(parts_path, fused_V):
    """Quantised vertex-set symmetric difference on the parts grid:
    the parts GLB's root node carries (translation, scale); both
    vertex sets are rounded onto that grid and compared as sets."""
    buf = Path(parts_path).read_bytes()
    js, _bin = _chunks(buf)
    root = js["nodes"][js["scenes"][0]["nodes"][0]]
    lo = np.array(root["translation"], dtype=np.float64)
    span = np.array(root["scale"], dtype=np.float64)
    parts_V, _ = merged(read_glb(parts_path))

    def grid(V):
        q = np.rint((V - lo) / span * 65535.0).clip(0, 65535).astype(np.int64)
        return np.unique(q, axis=0)

    gp, gf = grid(parts_V), grid(fused_V)
    sp = {tuple(r) for r in gp}
    sf = {tuple(r) for r in gf}
    return len(sp - sf), len(sf - sp)


# ----------------------------------------------------------------------
# Probe plumbing
# ----------------------------------------------------------------------

def run_probe(probe, args, timeout=1200):
    out = subprocess.run([probe] + args, capture_output=True, text=True, timeout=timeout)
    try:
        return out.returncode, json.loads(out.stdout)
    except Exception:
        return out.returncode, {"class": "PROBE-ERROR", "error": (out.stderr or out.stdout)[-400:]}


def sha256(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def tally(census):
    t = {"preserved": 0, "consumed": 0, "merged": 0, "single_mesh": 0}
    for p in census.get("parts", []):
        s = p["status"]["status"]
        if s == "preserved":
            t["preserved"] += 1
        elif s == "consumed-by-boolean":
            t["consumed"] += 1
        elif s == "merged-into":
            t["merged"] += 1
        elif s == "single-mesh":
            t["single_mesh"] += 1
    return t


def compare_expectation(slug, census, want):
    problems = []
    if census.get("shape") != want["shape"]:
        problems.append(f"shape {census.get('shape')} != expected {want['shape']}")
    got = tally(census)
    for k in ("preserved", "consumed", "merged", "single_mesh"):
        if got[k] != want[k]:
            problems.append(f"{k} tally {got[k]} != expected {want[k]}")
    if len(census.get("parts", [])) != want["parts"]:
        problems.append(f"part count {len(census.get('parts', []))} != expected {want['parts']}")
    return problems


def main():
    examples = Path(sys.argv[1])
    fixtures = Path(sys.argv[2])
    probe = sys.argv[3]
    expectations = json.loads(Path(sys.argv[4]).read_text(encoding="utf-8"))
    flags = []
    if "--bridge-flags" in sys.argv:
        flags = sys.argv[sys.argv.index("--bridge-flags") + 1].split()
    problems = []
    rows = []
    artefacts = {}

    for slug, want in sorted(expectations["programmes"].items()):
        if want["source"] == "example":
            pred = examples / slug / "pred.py"
        else:
            pred = fixtures / f"{slug}.py"
        if not pred.exists():
            problems.append((slug, f"programme file missing: {pred}"))
            continue
        # Census against the verifier-owned expectation.
        _rc, census = run_probe(probe, ["census", str(pred)])
        if "parts" not in census:
            problems.append((slug, f"census refused: {census.get('cause')}"))
            continue
        for p in compare_expectation(slug, census, want):
            problems.append((slug, "census: " + p))
        walk = expectations.get("walk_parts", {}).get(slug)
        if walk is not None and walk != len(census["parts"]):
            if slug not in expectations.get("adjudicated", {}):
                problems.append((slug, f"census {len(census['parts'])} != walk count {walk} "
                                       "with no adjudication recorded"))
        # Namespace: strict first; a strict refusal falls back to
        # permissive and is reported (the G-DET-1 discipline).
        namespace = "strict"
        _rc, v = run_probe(probe, ["validate", str(pred), "--namespace", "strict"])
        if v.get("verdict") != "VALID":
            namespace = "permissive"
            _rc, v = run_probe(probe, ["validate", str(pred), "--namespace", "permissive"])
            if v.get("verdict") != "VALID":
                problems.append((slug, f"invalid under both namespaces: {v.get('rendered')}"))
                continue
        # Two parts runs: twin-run byte identity on all three artefacts.
        runs = []
        for _ in range(2):
            rc, doc = run_probe(probe, ["run", str(pred), "--seed-key", slug,
                                         "--namespace", namespace,
                                         "--export", "parts"] + flags)
            if doc.get("class") != "OK":
                problems.append((slug, f"parts run failed: {doc.get('class')} "
                                         f"({(doc.get('record') or {}).get('error', '')})"))
                runs = None
                break
            runs.append(doc)
        if runs is None:
            continue
        h = [{k: sha256(r[k]) for k in ("glb", "parts_glb", "ledger")} for r in runs]
        if h[0] != h[1]:
            problems.append((slug, f"twin-run differs: {h[0]} vs {h[1]}"))
        doc = runs[0]
        job = Path(doc["job_dir"])
        artefacts[slug] = (job, doc)
        # Ledger accuracy against the run's own artefacts.
        rc, chk = run_probe(probe, ["ledger-check", "--prog", str(pred),
                                     "--ledger", doc["ledger"],
                                     "--parts-json", str(job / "parts.json"),
                                     "--parts-glb", doc["parts_glb"],
                                     "--fused-glb", doc["glb"]])
        if not chk.get("ok"):
            problems.append((slug, f"ledger-check failed: {chk.get('error')}"))
        # The section 10.5 cross-check.
        report = json.loads((job / "parts.json").read_text(encoding="utf-8"))
        rec = doc["record"]
        fused_faces = rec["glb_faces_counted"]
        if want["shape"] == "assembly":
            extracted = sum(report["member_faces_extracted"])
        else:
            extracted = report["result_faces_extracted"]
        if extracted != fused_faces:
            problems.append((slug, f"face agreement: runtime extracted {extracted}, "
                                   f"fused GLB carries {fused_faces}"))
        parts_nodes = read_glb(doc["parts_glb"])
        parts_faces = sum(len(f) for _n, _v, f in parts_nodes)
        dropped = extracted - parts_faces
        if dropped < 0:
            problems.append((slug, f"parts GLB carries {parts_faces} faces, more than "
                                   f"the {extracted} extracted"))
        reported_dropped = (sum(report.get("member_degenerate_dropped", []))
                             + report.get("result_degenerate_dropped", 0))
        if reported_dropped != dropped:
            problems.append((slug, f"degenerate accounting: writer reports "
                                   f"{reported_dropped} dropped, GLB counts imply {dropped}"))
        fused_V, fused_F = merged(read_glb(doc["glb"]))
        parts_V, parts_F = merged(parts_nodes)
        only_parts, only_fused = vertex_set_diff(doc["parts_glb"], fused_V)
        if only_parts or only_fused:
            problems.append((slug, f"vertex sets differ on the parts grid: "
                                   f"{only_parts} parts-only, {only_fused} fused-only"))
        ch = chamfer(parts_V, parts_F, fused_V, fused_F)
        if ch > TOL_CHAMFER:
            problems.append((slug, f"chamfer {ch:.2e} over tolerance {TOL_CHAMFER:.0e}"))
        rows.append((slug, namespace, len(census["parts"]), fused_faces,
                     parts_faces, dropped, ch))

    # ---- negative control: a hand-corrupted ledger must fail --------
    if "parts_positive" in artefacts:
        job, doc = artefacts["parts_positive"]
        pred = fixtures / "parts_positive.py"
        ledger = json.loads(Path(doc["ledger"]).read_text(encoding="utf-8"))
        corrupt = json.loads(json.dumps(ledger))
        corrupt["entries"][0]["status"] = "consumed-by-boolean"
        corrupt["entries"][0]["op"] = "cut"
        corrupt["entries"][0]["faces"] = None
        bad = job / "ledger_corrupt_status.json"
        bad.write_text(json.dumps(corrupt), encoding="utf-8")
        rc, chk = run_probe(probe, ["ledger-check", "--prog", str(pred),
                                     "--ledger", str(bad),
                                     "--parts-json", str(job / "parts.json"),
                                     "--parts-glb", doc["parts_glb"],
                                     "--fused-glb", doc["glb"]])
        if chk.get("ok"):
            problems.append(("control-negative", "status-corrupted ledger PASSED ledger-check"))
        corrupt2 = json.loads(json.dumps(ledger))
        corrupt2["entries"][1]["name"] = "not_the_part"
        bad2 = job / "ledger_corrupt_name.json"
        bad2.write_text(json.dumps(corrupt2), encoding="utf-8")
        rc, chk = run_probe(probe, ["ledger-check", "--prog", str(pred),
                                     "--ledger", str(bad2),
                                     "--parts-json", str(job / "parts.json"),
                                     "--parts-glb", doc["parts_glb"],
                                     "--fused-glb", doc["glb"]])
        if chk.get("ok"):
            problems.append(("control-negative", "name-corrupted ledger PASSED ledger-check"))

    # ---- sentinel pair: flipped expectations must be seen -----------
    sentinel_ok = True
    for slug, flip in (("parts_sentinel_keep", {"preserved": 0, "consumed": 2}),
                       ("parts_sentinel_consumed", {"preserved": 2, "consumed": 0})):
        want = dict(expectations["programmes"][slug])
        want.update(flip)
        _rc, census = run_probe(probe, ["census", str(fixtures / f"{slug}.py")])
        if not compare_expectation(slug, census, want):
            sentinel_ok = False
            problems.append(("sentinel", f"flipped expectation for {slug} was NOT detected"))
    if not sentinel_ok:
        print("G-PARTS: INVALID (sentinel pair failed)")

    for slug, namespace, nparts, ff, pf, dropped, ch in rows:
        print(f"{slug:18} {namespace:10} parts={nparts:3} fused={ff:7} parts_glb={pf:7} "
              f"degenerate_dropped={dropped:4} chamfer={ch:.2e}")
    if problems:
        for slug, p in problems:
            print(f"PROBLEM {slug}: {p}")
        print(f"G-PARTS: FAIL ({len(problems)} problems)")
        return 1
    print(f"G-PARTS: PASS ({len(rows)} programmes, "
          f"{sum(r[2] for r in rows)} parts accounted)")
    return 0


if __name__ == "__main__":
    sys.exit(main())
