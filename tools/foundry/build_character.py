# build_vivienne.py — D-654 pilot build. Run inside Blender 5.2.3 headless:
#   blender -b -Y --factory-startup --offline-mode -noaudio --python-exit-code 1
#           -P build_vivienne.py -- <workdir>
# Reads vivienne_spec.json from the workdir. Emits vivienne.blend,
# vivienne.glb and build_record.json in the workdir.
# Construction: parametric lofts/tubes joined under headhack discipline
# (neck = true ring weld, bridge band, no new verts at welds; UV layer
# named UVMap on every part before any join, snapshot-hashed).
import bpy
import json
import math
import os
import sys
from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
WORK = argv[0]
import copy as _copy
SPEC_RAW = json.load(open(os.path.join(WORK, argv[1])))
ZS = SPEC_RAW.get("z_scale", 1.0)
RS = SPEC_RAW.get("radial_scale", 1.0)
SPEC = _copy.deepcopy(SPEC_RAW)


def _scale_spec(s):
    for key in ("torso_sections", "pelvis_sections", "head_sections"):
        s[key] = [[r[0] * ZS, r[1] * RS, r[2] * RS, r[3] * RS]
                  + list(r[4:]) for r in s[key]]
    leg = s["leg"]
    leg["sections"] = [[r[0] * ZS, r[1] * RS, r[2] * RS, r[3] * RS]
                       + list(r[4:]) for r in leg["sections"]]
    leg["hip_x"] *= RS
    leg["shoe_below_z"] *= ZS
    s["head_cap_z"] *= ZS
    s["pelvis_cap_z"] *= ZS
    fc = s["face"]
    fc["eye_x"] *= RS
    fc["eye_z"] *= ZS
    fc["mouth_z"] *= ZS
    fc["brow_z"] *= ZS
    fc["eyeball_r"] *= RS
    fc["eyeball_centre_y"] *= RS
    fc["iris_r"] *= RS
    fc["pupil_r"] *= RS
    s["bust"]["z"] *= ZS
    s["bust"]["sigma"] *= ZS
    arm = s["arm"]
    for pt in ("shoulder", "elbow", "wrist"):
        arm[pt] = [arm[pt][0] * RS, arm[pt][1] * RS, arm[pt][2] * ZS]
    arm["radii"] = [r * RS for r in arm["radii"]]


_scale_spec(SPEC)
NAME = SPEC["character"]
PAL = SPEC["palette"]

FRONT = Vector((0.0, -1.0, 0.0))  # character faces -Y


def gauss(x, mu, sig):
    return math.exp(-((x - mu) ** 2) / (2.0 * sig * sig))


def sstep(a, b, x):
    if x <= a:
        return 0.0
    if x >= b:
        return 1.0
    t = (x - a) / (b - a)
    return t * t * (3.0 - 2.0 * t)


def ang_norm(a):
    while a > math.pi:
        a -= 2.0 * math.pi
    while a < -math.pi:
        a += 2.0 * math.pi
    return a


def _lipschitz_floor(samples, slope_max, dz):
    """The greatest slope-limited function at or below a dense 1-D
    profile: L(z) = min_j (r_j + S|z - z_j|). One-sided by design:
    it carves a too-steep descent into a ramp of slope S, and it
    never raises any sample -- profile minima and plateaus (the
    neck column itself, and with it every girth landmark) are
    preserved exactly."""
    n = len(samples)
    return [min(samples[j] + slope_max * abs(i - j) * dz
                for j in range(n)) for i in range(n)]


def _pl_interp(pts, z):
    """Piecewise-linear interpolation of sorted (z, value) points,
    clamped at the ends."""
    if z <= pts[0][0]:
        return pts[0][1]
    if z >= pts[-1][0]:
        return pts[-1][1]
    for i in range(len(pts) - 1):
        z0, v0 = pts[i]
        z1, v1 = pts[i + 1]
        if z0 <= z <= z1:
            t = (z - z0) / max(1e-12, z1 - z0)
            return v0 * (1.0 - t) + v1 * t
    return pts[-1][1]


def continuous_neck_band(spec, slope_max=1.30):
    """Factory Cure B -- continuous field application over the neck
    band (Maren-vs-ZZZ census 2026-12-25, row 4 + disposition).

    The torso and head section stacks meet at the neck ring. As
    authored, the torso's shoulder slope plunges from chest width
    to neck width over ~1 cm of loft rows (per-row radii steps of
    up to 43% of the mean neck radius, against 21-24% on the
    reference construction): a stepped silhouette -- the visible
    neck folds. This pass treats the two stacks' radius profiles
    as ONE continuous profile across the band, replaces it inside
    the band by its slope-limited floor (max slope `slope_max`,
    in scaled-frame metres per metre; the floor never raises a
    sample, so the neck column and its girths are preserved
    exactly and the shoulder mass is carved into a continuous
    trapezius ramp), feathers the correction to zero at the band
    edges, and re-samples both stacks from the processed profile.
    The two join rings (torso top / head bottom, same z) are
    anchored: they keep their authored radii exactly -- the neck
    column's own ring is a governed spec value (the factory's
    neck-girth landmark reads that ring), and the fold defect is
    the slope that feeds it, not the column's size. Radii only:
    section heights, segment counts, centres and every other spec
    field are untouched, and outside the feathered band the
    profile is byte-identical to the authored one."""
    torso = [list(r) for r in spec["torso_sections"]]
    head = [list(r) for r in spec["head_sections"]]
    band_lo, band_hi = 1.36 * ZS, 1.56 * ZS
    feather = 0.02
    slope = slope_max * RS / ZS
    step = 0.001

    def rows(secs):
        out = []
        for r in secs:
            n = r[4] if len(r) > 4 else 128
            out.append((r[0], r[1], r[2], r[3], n))
        return out

    t_rows = sorted(rows(torso))
    h_rows = sorted(rows(head))
    rx_pts = {}
    ry_pts = {}
    for (z, rx, ry, cy, n) in t_rows + h_rows:
        if z not in rx_pts or rx > rx_pts[z]:
            rx_pts[z] = rx
        if z not in ry_pts or ry > ry_pts[z]:
            ry_pts[z] = ry
    rx_line = sorted(rx_pts.items())
    ry_line = sorted(ry_pts.items())
    z0 = band_lo - feather - 0.03
    z1 = band_hi + feather + 0.03
    grid = []
    z = z0
    while z <= z1 + 1e-9:
        grid.append(z)
        z += step
    rx_env = _lipschitz_floor([_pl_interp(rx_line, g) for g in grid],
                              slope, step)
    ry_env = _lipschitz_floor([_pl_interp(ry_line, g) for g in grid],
                              slope, step)
    env_rx = list(zip(grid, rx_env))
    env_ry = list(zip(grid, ry_env))

    def final(z):
        w = sstep(band_lo - feather, band_lo + feather, z) \
            * (1.0 - sstep(band_hi - feather, band_hi + feather, z))
        if w <= 0.0:
            return None
        return (_pl_interp(rx_line, z) * (1.0 - w)
                + _pl_interp(env_rx, z) * w,
                _pl_interp(ry_line, z) * (1.0 - w)
                + _pl_interp(env_ry, z) * w)

    join_zs = (max(z for (z, rx, ry, cy, n) in t_rows),
               min(z for (z, rx, ry, cy, n) in h_rows))

    def process(secs, rows_sorted):
        out = []
        for (z, rx, ry, cy, n) in rows_sorted:
            f = final(z)
            anchored = any(abs(z - jz) < 1e-6 for jz in join_zs)
            if f is not None and not anchored:
                rx, ry = f
            out.append([z, rx, ry, cy, n])
        keep4 = len(secs[0]) == 4
        res = []
        for (z, rx, ry, cy, n) in out:
            res.append([z, rx, ry, cy] if keep4 else [z, rx, ry, cy, n])
        res.sort(key=lambda r: r[0],
                 reverse=(secs[0][0] > secs[-1][0]))
        return res

    spec["torso_sections"] = process(torso, t_rows)
    spec["head_sections"] = process(head, h_rows)


class Part:
    """Plain-python geometry accumulator: verts, faces (with material
    name), per-vertex zone tags, per-vertex weight dicts, UVs."""

    def __init__(self, name):
        self.name = name
        self.verts = []   # Vector
        self.faces = []   # (tuple of idx, material name)
        self.zones = []   # str per vertex
        self.weights = []  # dict bone->float per vertex
        self.uvs = []     # (u, v) per vertex

    def add_vert(self, co, zone="SKIN", weights=None, uv=(0.0, 0.0)):
        self.verts.append(Vector(co))
        self.zones.append(zone)
        self.weights.append(dict(weights) if weights else {})
        self.uvs.append(uv)
        return len(self.verts) - 1

    def add_face(self, idxs, mat):
        self.faces.append((tuple(idxs), mat))

    def merge(self, other):
        off = len(self.verts)
        self.verts.extend(other.verts)
        self.zones.extend(other.zones)
        self.weights.extend(other.weights)
        self.uvs.extend(other.uvs)
        for idxs, mat in other.faces:
            self.faces.append((tuple(i + off for i in idxs), mat))
        return off

    def signed_volume(self):
        v = 0.0
        for idxs, _ in self.faces:
            a = self.verts[idxs[0]]
            for k in range(1, len(idxs) - 1):
                b = self.verts[idxs[k]]
                c = self.verts[idxs[k + 1]]
                v += a.dot(b.cross(c)) / 6.0
        return v

    def flip_all(self):
        self.faces = [(tuple(reversed(idxs)), mat) for idxs, mat in self.faces]


def loft(part, sections, mat_fn, zone_fn, weight_fn, cap_bottom=False,
         cap_top=False, phase=0.0):
    """sections: list of (z, rx, ry, cy, n). Rings CCW from +X axis.
    Returns list of ring index-lists."""
    sections = [tuple(s) + (24,) if len(s) == 4 else tuple(s)
                for s in sections]
    rings = []
    vpar = 0.0
    for si, (z, rx, ry, cy, n) in enumerate(sections):
        ring = []
        for k in range(n):
            th = phase + 2.0 * math.pi * k / n
            x = rx * math.cos(th)
            y = cy + ry * math.sin(th)
            co = Vector((x, y, z))
            zone = zone_fn(si, k, th, co) if zone_fn else "SKIN"
            w = weight_fn(si, k, th, co) if weight_fn else {}
            ring.append(part.add_vert(co, zone, w,
                                      (k / n, vpar)))
        rings.append(ring)
        vpar += 0.1
    for si in range(len(sections) - 1):
        connect_rings(part, rings[si], sections[si][0],
                      rings[si + 1], sections[si + 1][0],
                      lambda k, upper, si=si: mat_fn(si, k, upper))
    if cap_bottom:
        z, rx, ry, cy, n = sections[0]
        for k in range(n):
            c = part.add_vert(Vector((0.0, cy, z - 0.008)), "SKIN",
                              weight_fn(0, 0, 0.0, Vector((0, cy, z))) if weight_fn else {},
                              (0.5, 0.0))
            part.add_face((c, rings[0][(k + 1) % n], rings[0][k]),
                          mat_fn(0, k, False))
    if cap_top:
        z, rx, ry, cy, n = sections[-1]
        for k in range(n):
            c = part.add_vert(Vector((0.0, cy, z + 0.010)), "SKIN",
                              weight_fn(len(sections) - 1, 0, 0.0,
                                        Vector((0, cy, z))) if weight_fn else {},
                              (0.5, 1.0))
            part.add_face((c, rings[-1][k], rings[-1][(k + 1) % n]),
                          mat_fn(len(sections) - 1, k, True))
    return rings


def ring_angles(part, ring):
    out = []
    for i in ring:
        v = part.verts[i]
        out.append(math.atan2(v.y, v.x))
    return out


def connect_rings(part, ra, za, rb, zb, mat_fn):
    """Zipper-connect two polar-ordered rings (either may be the upper).
    Emits triangles; mat_fn(k, upper_bool) names the material."""
    na, nb = len(ra), len(rb)
    aa = ring_angles(part, ra)
    ab = ring_angles(part, rb)
    # unwrap both to start near -pi and be monotonic
    def unwrap(a):
        out = [a[0]]
        for x in a[1:]:
            y = x
            while y < out[-1] - 1e-9:
                y += 2.0 * math.pi
            out.append(y)
        return out
    ua, ub = unwrap(aa), unwrap(ab)
    i = j = 0
    # walk: at each step advance the ring whose next angle is smaller
    seq = []
    ia, ib = 0, 0
    pts_a = ua + [ua[0] + 2.0 * math.pi]
    pts_b = ub + [ub[0] + 2.0 * math.pi]
    while ia < na or ib < nb:
        if ib >= nb or (ia < na and pts_a[ia + 1] <= pts_b[ib + 1]):
            seq.append(('a', ia % na, (ia + 1) % na))
            ia += 1
        else:
            seq.append(('b', ib % nb, (ib + 1) % nb))
            ib += 1
    # build triangles between consecutive seq entries
    # current frontier: a-index ai (vert ra[ai]), b-index bi (vert rb[bi])
    ai, bi = 0, 0
    for kind, _cur, nxt in seq:
        if kind == 'a':
            part.add_face((ra[ai], ra[nxt], rb[bi]), mat_fn(ai, zb > za))
            ai = nxt
        else:
            part.add_face((ra[ai], rb[nxt], rb[bi]), mat_fn(bi, zb > za))
            bi = nxt


def tube(part, frames, mat_fn, zone_fn, weight_fn, cap_start=False,
         cap_end=False):
    """frames: list of (centre Vector, N Vector, B Vector, r, extra)
    rings all with the same segment count (segments = len of first
    frame's seg count passed via frames[i][4]['n'])."""
    rings = []
    n = frames[0][4]["n"]
    for fi, (c, nrm, binm, r, extra) in enumerate(frames):
        ring = []
        for k in range(n):
            a = 2.0 * math.pi * k / n
            off = nrm * (math.cos(a) * r) + binm * (math.sin(a) * r)
            fl = extra.get("flare", 0.0)
            if fl != 0.0:
                # signed flare: fl > 0 boosts the binm-negative half,
                # fl < 0 boosts the binm-positive half (folding side)
                s = math.sin(a) * (1.0 if fl > 0.0 else -1.0)
                if s < 0.0:
                    off += off.normalized() * (abs(fl) * r * -s)
            co = c + off
            zone = zone_fn(fi, k, a, co) if zone_fn else "SKIN"
            w = weight_fn(fi, k, a, co) if weight_fn else {}
            ring.append(part.add_vert(co, zone, w, (k / n, fi * 0.1)))
        rings.append(ring)
    for fi in range(len(frames) - 1):
        ra, rb = rings[fi], rings[fi + 1]
        for k in range(n):
            k1 = (k + 1) % n
            part.add_face((ra[k], ra[k1], rb[k1], rb[k]),
                          mat_fn(fi, k))
    if cap_start:
        c = frames[0][0] - frames[0][4].get("axis", Vector((0, 0, 1))) * 0.004
        ci = part.add_vert(c, "SKIN", weight_fn(0, 0, 0.0, c) if weight_fn else {}, (0.5, 0.0))
        for k in range(n):
            part.add_face((ci, rings[0][(k + 1) % n], rings[0][k]), mat_fn(0, k))
    if cap_end:
        c = frames[-1][0] + frames[-1][4].get("axis", Vector((0, 0, 1))) * 0.004
        ci = part.add_vert(c, "SKIN", weight_fn(len(frames) - 1, 0, 0.0, c) if weight_fn else {}, (0.5, 1.0))
        for k in range(n):
            part.add_face((ci, rings[-1][k], rings[-1][(k + 1) % n]), mat_fn(len(frames) - 1, k))
    return rings


def frame_at(centre, tangent):
    t = tangent.normalized()
    ref = Vector((0.0, 0.0, 1.0))
    if abs(t.dot(ref)) > 0.93:
        ref = Vector((1.0, 0.0, 0.0))
    n = (ref - t * ref.dot(t)).normalized()
    b = t.cross(n)
    return n, b


# ---------------------------------------------------------------- weights
def w_torso(z):
    """Spine-chain weights by height: exactly the two bones bracketing
    z, blended over a 0.05 band at each joint. Sums to 1.0 always."""
    chain = [("mixamorig:Hips", -1.0), ("mixamorig:Spine", 0.98 * ZS),
             ("mixamorig:Spine1", 1.10 * ZS), ("mixamorig:Spine2", 1.22 * ZS),
             ("mixamorig:Neck", 1.42 * ZS), ("mixamorig:Head", 1.475 * ZS)]
    for i in range(len(chain) - 1):
        b1, z1 = chain[i + 1]
        if z < z1 - 0.025:
            return {chain[i][0]: 1.0}
        if z <= z1 + 0.025:
            f = sstep(z1 - 0.025, z1 + 0.025, z)
            return {chain[i][0]: 1.0 - f, b1: f}
    return {chain[-1][0]: 1.0}


def w_leg(z, side):
    """side: 'Left'/'Right'. Bands by z with smooth transitions."""
    up = "mixamorig:%sUpLeg" % side
    leg = "mixamorig:%sLeg" % side
    foot = "mixamorig:%sFoot" % side
    hips = "mixamorig:Hips"
    w = {}
    f_hip = sstep(0.80 * ZS, 0.88 * ZS, z)
    w[hips] = f_hip
    rem = 1.0 - f_hip
    f_leg = sstep(0.42 * ZS, 0.55 * ZS, z)
    w[up] = rem * f_leg
    rem2 = rem * (1.0 - f_leg)
    f_foot = 1.0 - sstep(0.08 * ZS, 0.17 * ZS, z)
    w[leg] = rem2 * (1.0 - f_foot)
    w[foot] = rem2 * f_foot
    return {k: v for k, v in w.items() if v > 1e-4}


def w_head(z):
    if z >= 1.50 * ZS:
        return {"mixamorig:Head": 1.0}
    f = sstep(1.458 * ZS, 1.50 * ZS, z)
    return {"mixamorig:Neck": 1.0 - f, "mixamorig:Head": f}


# ---------------------------------------------------------------- torso
RECORD = {"weld_rings": {}, "parts": {}}


def build_torso():
    secs = [tuple(s) + (24,) for s in SPEC["torso_sections"]]
    bust = SPEC["bust"]

    def mat_fn(si, k, upper):
        return "Skin"

    def weight_fn(si, k, th, co):
        return w_torso(co.z)

    def zone_fn(si, k, th, co):
        return "SKIN"

    # bust modulation baked into section radii is wrong axis-wise; apply
    # as post-displacement below instead.
    p = Part("torso")
    rings = loft(p, secs, mat_fn, zone_fn, weight_fn, cap_bottom=True)
    # bust: front gaussian mound
    for i, v in enumerate(p.verts):
        f = max(0.0, -math.sin(math.atan2(v.y, v.x)))
        d = bust["amp"] * gauss(v.z, bust["z"], bust["sigma"]) * f * f
        if d > 0.0:
            p.verts[i] = v + Vector((0.0, -d, 0.0))
    RECORD["parts"]["torso"] = {"verts": len(p.verts), "faces": len(p.faces)}
    RECORD["weld_rings"]["neck_body_ring_verts"] = 24
    return p, rings


def build_pelvis_legs():
    p = Part("pelvis")
    secs = [tuple(s) + (24,) for s in SPEC["pelvis_sections"]]

    def wfn(si, k, th, co):
        if co.z >= 0.86 * ZS:
            w = w_torso(co.z)
            return w
        side = "Left" if co.x >= 0 else "Right"
        wl = w_leg(co.z, side)
        f = sstep(0.80 * ZS, 0.86 * ZS, co.z)
        out = {"mixamorig:Hips": f}
        for k2, v2 in wl.items():
            if k2 != "mixamorig:Hips":
                out[k2] = v2 * (1.0 - f)
        return {k: v for k, v in out.items() if v > 1e-4}

    _lm = SPEC.get("leg_mat")
    loft(p, secs, lambda si, k, u: (_lm if _lm else "Skin"), None, wfn,
         cap_bottom=True)
    leg = SPEC["leg"]
    for side_sign, side in ((1.0, "Left"), (-1.0, "Right")):
        lsecs = []
        for (z, rx, ry, cy) in leg["sections"]:
            lsecs.append((z, rx, ry, cy, leg["ring_segments"]))
        # legs loft along z with centre x offset: emulate via loft then
        # translate x.
        lp = Part("leg_" + side)
        cx = side_sign * leg["hip_x"]

        def mfn(si, k, upper, secs=leg["sections"]):
            if secs[si][0] <= leg["shoe_below_z"]:
                return "Shoe"
            lm = SPEC.get("leg_mat")
            if lm and secs[si][0] <= SPEC.get("leg_mat_top", 0.94 * ZS) \
                    and secs[si][0] >= SPEC.get("leg_mat_bottom", 0.0):
                return lm
            return "Skin"

        def wfn2(si, k, th, co, side=side):
            w = w_leg(co.z, side)
            if co.z < 0.05 and co.y < -0.05:
                tb = "mixamorig:%sToeBase" % side
                ft = "mixamorig:%sFoot" % side
                w[tb] = w.get(ft, 0.0) * 0.6
                w[ft] = w.get(ft, 0.0) * 0.4
            return w

        loft(lp, lsecs, mfn, None, wfn2, cap_bottom=False, cap_top=True)
        for i, v in enumerate(lp.verts):
            lp.verts[i] = Vector((v.x + cx, v.y, v.z))
        p.merge(lp)
    RECORD["parts"]["pelvis_legs"] = {"verts": len(p.verts), "faces": len(p.faces)}
    return p


def build_arm(side_sign, side):
    arm = SPEC["arm"]
    S = Vector(arm["shoulder"]) * Vector((side_sign, 1, 1))
    E = Vector(arm["elbow"]) * Vector((side_sign, 1, 1))
    W = Vector(arm["wrist"]) * Vector((side_sign, 1, 1))
    radii = arm["radii"]
    n = arm["ring_segments"]
    # section centres along S->E->W polyline
    pts = []
    seg1 = [S.lerp(E, t / 3.0) for t in range(4)]          # 0..3
    seg2 = [E.lerp(W, t / 4.0) for t in range(1, 5)]       # 4..7
    pts = seg1 + seg2
    frames = []
    for i, c in enumerate(pts):
        if i == 0:
            tan = (pts[1] - pts[0])
        elif i == len(pts) - 1:
            tan = (pts[-1] - pts[-2])
        else:
            tan = (pts[i + 1] - pts[i - 1])
        nrm, binm = frame_at(c, tan)
        frames.append((c, nrm, binm, radii[i], {"n": n, "axis": tan.normalized()}))
    sh = "mixamorig:%sShoulder" % side
    ar = "mixamorig:%sArm" % side
    fa = "mixamorig:%sForeArm" % side
    ha = "mixamorig:%sHand" % side
    ring_w = [
        {"mixamorig:Spine2": 0.5, sh: 0.5},
        {sh: 0.45, ar: 0.55},
        {ar: 1.0},
        {ar: 0.55, fa: 0.45},
        {fa: 1.0},
        {fa: 1.0},
        {fa: 0.8, ha: 0.2},
        {fa: 0.45, ha: 0.55},   # wrist weld ring: matches hand side
    ]

    def wfn(fi, k, a, co):
        return ring_w[fi]

    p = Part("arm_" + side)
    rings = tube(p, frames, lambda fi, k: "Skin", None, wfn,
                 cap_start=True, cap_end=False)
    RECORD["parts"]["arm_" + side] = {"verts": len(p.verts), "faces": len(p.faces)}
    return p, rings[-1], W


print("part 1 loaded")


# ---------------------------------------------------------------- head
def build_head():
    fc = SPEC["face"]
    secs = [tuple(s) for s in SPEC["head_sections"]]
    p = Part("head")
    rings = loft(p, secs, lambda si, k, u: "Skin", None,
                 lambda si, k, th, co: w_head(co.z), cap_top=True)
    ex, ez = fc["eye_x"], fc["eye_z"]
    # --- sculpt: nose, lips, chin, sockets (radial/front displacements)
    for i, v in enumerate(p.verts):
        th = math.atan2(v.y, v.x)
        front = max(0.0, -math.sin(th))
        if front < 0.25:
            continue
        d = Vector((0.0, 0.0, 0.0))
        # nose: gaussian bump centred z 1.554 (raw frame; the loft is
        # z-scaled, so the sculpt centres scale by ZS -- fleet frame
        # cure, see the zone note below)
        d.y -= 0.0115 * gauss(v.z, 1.554 * ZS, 0.0095) * gauss(th, -math.pi / 2, 0.17)
        # nose bridge softening
        d.y -= 0.0035 * gauss(v.z, 1.568 * ZS, 0.010) * gauss(th, -math.pi / 2, 0.13)
        # lip ridge
        d.y -= 0.0038 * gauss(v.z, fc["mouth_z"], 0.006) * gauss(th, -math.pi / 2, 0.30)
        # chin
        d.y -= 0.0042 * gauss(v.z, 1.480 * ZS, 0.006) * gauss(th, -math.pi / 2, 0.26)
        # eye sockets: shallow dents at eye centres
        for s in (1.0, -1.0):
            dd = math.hypot(v.x - s * ex, v.z - ez)
            d.y += 0.0038 * gauss(dd, 0.0, 0.014) * front
        p.verts[i] = v + d
    # --- zones by final position
    # fleet zone cure (2026-11-27, census lesson L-40): the literal
    # bands index a ring frame the loft does not have -- the raw LIP
    # band [1.5065, 1.5225] falls BETWEEN the mouth-bracketing section
    # rings (raw z 1.505 / 1.528), so LIP was empty on 14 of 24 Fleet-A
    # rigs and partial on 9 more at every ZS, and the lid ellipse
    # caught only the verts that happened to fall inside it (LID_L = 0
    # on five rigs). Zones are now derived from the artefact's own
    # section rings, in the artefact's own (scaled) frame: the two
    # rings bracketing the scaled mouth_z are the lips; the rings from
    # the highest ring below the eye line upward carry the lids,
    # split at the eye line. Ported from the Lana rung-1 cure
    # (build_character_rung1.py); census + proof in
    # ~/workspace/fleet-zone-census-20261127/RECORD.md and
    # ~/workspace/fleet-builder-cure-20261127/RECORD.md.
    _szs = [s2[0] for s2 in secs]
    _mlo = max(z for z in _szs if z < fc["mouth_z"])
    _mhi = min(z for z in _szs if z > fc["mouth_z"])
    _elo = max(z for z in _szs if z < ez - 0.001)
    for i, v in enumerate(p.verts):
        zone = "SKIN"
        if v.y < -0.038:
            for s, nm in ((1.0, "L"), (-1.0, "R")):
                if abs(v.x - s * ex) <= 0.022 and v.z >= _elo - 0.001:
                    zone = ("LID_U_" + nm) if v.z >= ez - 0.001 else ("LID_L_" + nm)
        if abs(v.x) <= 0.021 and _mlo - 0.001 <= v.z <= _mhi + 0.001 and v.y < -0.040:
            zone = "LIP"
        p.zones[i] = zone
    # lip material on faces spanning the two lip rings
    for fi, (idxs, mat) in enumerate(p.faces):
        c = sum((p.verts[i] for i in idxs), Vector()) / len(idxs)
        if abs(c.x) <= 0.019 and _mlo < c.z < _mhi and c.y < -0.044:
            p.faces[fi] = (idxs, "Lip")
    # --- eye assemblies, lashes, brows, teeth, mouth interior, ears
    heart_targets = {}
    for s, nm in ((1.0, "L"), (-1.0, "R")):
        eb = "mixamorig:%sEye" % ("Left" if s > 0 else "Right")
        C = Vector((s * ex, fc["eyeball_centre_y"], ez))
        # eyeball sphere, pole along Y
        lat_n, lon_n = 7, 12
        base0 = len(p.verts)
        for li in range(lat_n + 1):
            t = math.pi * li / lat_n
            rr = fc["eyeball_r"] * math.sin(t)
            yy = -fc["eyeball_r"] * math.cos(t)
            for kj in range(lon_n):
                a = 2.0 * math.pi * kj / lon_n
                co = C + Vector((rr * math.cos(a), yy, rr * math.sin(a)))
                p.add_vert(co, "EYE_S", {eb: 1.0}, (kj / lon_n, li / lat_n))
        for li in range(lat_n):
            for kj in range(lon_n):
                a0 = base0 + li * lon_n + kj
                a1 = base0 + li * lon_n + (kj + 1) % lon_n
                b0 = base0 + (li + 1) * lon_n + kj
                b1 = base0 + (li + 1) * lon_n + (kj + 1) % lon_n
                p.add_face((a0, b0, b1, a1), "Sclera")
        # iris / pupil / heart / highlight discs (facing -Y)
        Ci = C + Vector((0.0, -0.0118, 0.0))

        def disc(centre, r, zone, mat, n=14):
            ci = p.add_vert(centre, zone, {eb: 1.0}, (0.5, 0.5))
            ring = []
            for kj in range(n):
                a = 2.0 * math.pi * kj / n
                ring.append(p.add_vert(
                    centre + Vector((r * math.cos(a), 0.0, r * math.sin(a))),
                    zone, {eb: 1.0}, (0.5 + 0.5 * math.cos(a), 0.5 + 0.5 * math.sin(a))))
            for kj in range(n):
                p.add_face((ci, ring[(kj + 1) % n], ring[kj]), mat)
            return ring

        disc(Ci, fc["iris_r"], "EYE_I", "Iris")
        disc(Ci + Vector((0.0, -0.0011, 0.0)), fc["pupil_r"], "PUPIL", "Pupil")
        disc(Ci + Vector((s * -0.0021, -0.0006, 0.0031)), 0.0016, "EYE_I",
             "Sclera")
        # heart: collapsed at pupil centre in basis; targets stored
        hcen = Ci + Vector((0.0, -0.0016, 0.0))
        hci = p.add_vert(hcen, "HEART", {eb: 1.0}, (0.5, 0.5))
        hn = 14
        for kj in range(hn):
            t = 2.0 * math.pi * kj / hn
            hx = 16.0 * math.sin(t) ** 3
            hy = (13.0 * math.cos(t) - 5.0 * math.cos(2 * t)
                  - 2.0 * math.cos(3 * t) - math.cos(4 * t))
            tgt = hcen + Vector((hx * 0.00021, 0.0, hy * 0.00021))
            vi = p.add_vert(hcen, "HEART", {eb: 1.0}, (0.5, 0.5))
            heart_targets[vi] = tgt
        hring = list(range(hci + 1, hci + 1 + hn))
        for kj in range(hn):
            p.add_face((hci, hring[(kj + 1) % hn], hring[kj]), "Heart")
        # lashes: upper + lower ribbons on the face surface
        for upper in (True, False):
            zone = ("LASH_U_" + nm) if upper else ("LASH_D_" + nm)
            rad = 0.0148 if upper else 0.0138
            wid = 0.0013 if upper else 0.0007
            a0, a1 = (0.10, math.pi - 0.10) if upper else (math.pi + 0.25, 2 * math.pi - 0.25)
            steps = 10
            prev = None
            for si in range(steps + 1):
                a = a0 + (a1 - a0) * si / steps
                lx = math.cos(a) * rad * 1.18
                lz = math.sin(a) * rad * 0.82
                ctr = Vector((C.x + lx, 0.0, C.z + lz))
                # surface y at (x,z): ellipsoid approx of the head
                fx = ctr.x / 0.0705
                fz = (ctr.z - 1.578) / 0.052
                sy = -0.0605 * math.sqrt(max(0.05, 1.0 - fx * fx * 0.55 - fz * fz)) - 0.0008
                ctr.y = sy
                na = Vector((math.cos(a) * 1.18, 0.0, math.sin(a) * 0.82)).normalized()
                v_in = p.add_vert(ctr - na * wid, zone, {"mixamorig:Head": 1.0}, (si / steps, 0.0))
                v_out = p.add_vert(ctr + na * wid, zone, {"mixamorig:Head": 1.0}, (si / steps, 0.05))
                if prev is not None:
                    p.add_face((prev[0], v_in, v_out, prev[1]), "Lash")
                prev = (v_in, v_out)
        # brow ribbon
        steps = 8
        prev = None
        for si in range(steps + 1):
            t = si / steps
            bx = s * (0.011 + 0.041 * t)
            bz = fc["brow_z"] + 0.0042 * math.sin(math.pi * t) - 0.0015 * t
            fx = bx / 0.0695
            fz = (bz - 1.578) / 0.052
            by = -0.0595 * math.sqrt(max(0.05, 1.0 - fx * fx * 0.6 - fz * fz)) - 0.0012
            v0 = p.add_vert(Vector((bx, by, bz - 0.0015)), "BROW_" + nm,
                            {"mixamorig:Head": 1.0}, (t, 0.0))
            v1 = p.add_vert(Vector((bx, by - 0.0006, bz + 0.0015)), "BROW_" + nm,
                            {"mixamorig:Head": 1.0}, (t, 0.05))
            if prev is not None:
                p.add_face((prev[0], v0, v1, prev[1]), "Brow")
            prev = (v0, v1)
        # ear: ellipsoid (thickness 0.005, width 0.008, height 0.014)
        # constants are canonical: scale them like every SPEC field
        # (an unscaled ear floats off the scaled head — Yui, ZS 0.893)
        ec = Vector((s * 0.0695 * RS, -0.002 * RS, 1.566 * ZS))
        b0 = len(p.verts)
        for li in range(5):
            t = math.pi * li / 4
            cz = 0.014 * ZS * math.cos(t)
            rxr = 0.005 * RS * math.sin(t)
            ryr = 0.008 * RS * math.sin(t)
            for kj in range(8):
                a = 2.0 * math.pi * kj / 8
                co = ec + Vector((rxr * math.cos(a), ryr * math.sin(a), cz))
                p.add_vert(co, "SKIN", {"mixamorig:Head": 1.0}, (kj / 8, li / 4))
        for li in range(4):
            for kj in range(8):
                a0 = b0 + li * 8 + kj
                a1 = b0 + li * 8 + (kj + 1) % 8
                b1 = b0 + (li + 1) * 8 + kj
                b2 = b0 + (li + 1) * 8 + (kj + 1) % 8
                p.add_face((a0, a1, b2, b1), "Skin")
    # teeth + mouth interior (z literals scale with the frame --
    # fleet frame cure, as the sculpt centres above)
    tc = Vector((0.0, -0.0508, 1.5160 * ZS))
    tv = []
    for dx in (-0.0105, 0.0105):
        for dy in (-0.0012, 0.0012):
            for dz in (-0.0028, 0.0028):
                tv.append(p.add_vert(tc + Vector((dx, dy, dz)), "TEETH",
                                     {"mixamorig:Head": 1.0}, (0.5, 0.5)))
    quads = [(0, 1, 3, 2), (4, 6, 7, 5), (0, 4, 5, 1), (2, 3, 7, 6),
             (0, 2, 6, 4), (1, 5, 7, 3)]
    for q in quads:
        p.add_face(tuple(tv[i] for i in q), "Teeth")
    mci = p.add_vert(Vector((0.0, -0.0498, 1.5135 * ZS)), "MOUTH_IN",
                     {"mixamorig:Head": 1.0}, (0.5, 0.5))
    mring = []
    for kj in range(12):
        a = 2.0 * math.pi * kj / 12
        mring.append(p.add_vert(
            Vector((0.0085 * math.cos(a), -0.0498, 1.5135 * ZS + 0.0058 * math.sin(a))),
            "MOUTH_IN", {"mixamorig:Head": 1.0}, (0.5, 0.5)))
    for kj in range(12):
        p.add_face((mci, mring[(kj + 1) % 12], mring[kj]), "Mouth")
    RECORD["parts"]["head"] = {"verts": len(p.verts), "faces": len(p.faces)}
    RECORD["weld_rings"]["neck_head_ring_verts"] = 24
    if SPEC.get("freckles"):
        fc2 = SPEC["face"]
        ez2 = fc2["eye_z"]
        secs2 = SPEC["head_sections"]
        spots = [(-0.034, -0.030), (-0.027, -0.033), (-0.020, -0.029),
                 (-0.013, -0.032), (0.013, -0.032), (0.020, -0.029),
                 (0.027, -0.033), (0.034, -0.030), (-0.006, -0.021),
                 (0.006, -0.021), (-0.030, -0.041), (-0.023, -0.043),
                 (0.023, -0.043), (0.030, -0.041)]
        for (fx, dz) in spots:
            fz = ez2 + dz
            row = min(secs2, key=lambda r: abs(r[0] - fz))
            fy = row[3] - row[2] * math.sqrt(max(0.02, 1.0 - (fx / row[1]) ** 2)) - 0.0008
            cen = p.add_vert(Vector((fx, fy, fz)), "SKIN", w_head(fz),
                             (0.5, 0.5))
            ring = []
            for k in range(6):
                a = 2.0 * math.pi * k / 6.0
                ring.append(p.add_vert(
                    Vector((fx + 0.0016 * math.cos(a), fy - 0.0002,
                            fz + 0.0016 * math.sin(a))),
                    "SKIN", w_head(fz), (0.5, 0.5)))
            for k in range(6):
                p.add_face((cen, ring[k], ring[(k + 1) % 6]), "Freckle")
    return p, heart_targets, rings[0]


# ---------------------------------------------------------------- hands
def build_hand(side_sign, W):
    """Left hand at wrist W (world). Returns (part, joints, wrist_ring)
    joints: {finger: [p0, p1, p2, p3]} world positions."""
    hd = SPEC["hand"]
    p = Part("hand")
    # palm: loft along z, sections ascending (knuckle -> wrist)
    secs = [
        (W.z - 0.082, 0.035, 0.0130, W.y, hd["wrist_ring_segments"]),
        (W.z - 0.055, 0.036, 0.0140, W.y, hd["wrist_ring_segments"]),
        (W.z - 0.028, 0.034, 0.0135, W.y, hd["wrist_ring_segments"]),
        (W.z - 0.000, 0.030, 0.0135, W.y, hd["wrist_ring_segments"]),
    ]

    def palm_w(si, k, th, co):
        if si == len(secs) - 1:
            return {"mixamorig:LeftForeArm": 0.45, "mixamorig:LeftHand": 0.55}
        return {"mixamorig:LeftHand": 1.0}

    rings = loft(p, secs, lambda si, k, u: "Skin",
                 lambda si, k, th, co: "PALM", palm_w, cap_bottom=True)
    for i, v in enumerate(p.verts):
        p.verts[i] = Vector((v.x + W.x, v.y, v.z))
    wrist_ring = rings[-1]
    joints = {}
    finger_rings = {}
    flex_axis = Vector((-1.0, 0.0, 0.0))

    def rot(v, axis, ang):
        return v * math.cos(ang) + axis.cross(v) * math.sin(ang) \
            + axis * (axis.dot(v) * (1.0 - math.cos(ang)))

    for fname, fs in hd["fingers"].items():
        base = W + Vector(fs["base"])
        d0 = Vector(fs["dir"]).normalized()
        L = fs["lengths"]
        curl = [math.radians(hd["joint_curl_deg"][0]),
                math.radians(hd["joint_curl_deg"][1])]
        d1 = rot(d0, flex_axis, curl[0])
        d2 = rot(d1, flex_axis, curl[1])
        j0 = base
        j1 = j0 + d0 * L[0]
        j2 = j1 + d1 * L[1]
        j3 = j2 + d2 * L[2]
        joints[fname] = [j0, j1, j2, j3]
        r = fs["radius"]
        path = [
            (j0 - d0 * 0.010, r * 1.02),
            (j0 + d0 * L[0] * 0.45, r * 0.97),
            (j1, r * 1.0),
            (j1 + d1 * L[1] * 0.45, r * 0.92),
            (j2, r * 0.95),
            (j2 + d2 * L[2] * 0.5, r * 0.84),
            (j2 + d2 * L[2] * 0.92, r * 0.60),
            (j3, r * 0.30),
        ]
        frames = []
        for ci, (c, rr) in enumerate(path):
            if ci == 0:
                tan = (path[1][0] - path[0][0])
            elif ci == len(path) - 1:
                tan = (path[-1][0] - path[-2][0])
            else:
                tan = (path[ci + 1][0] - path[ci - 1][0])
            nrm, binm = frame_at(c, tan)
            fl = 0.0
            if ci in (2, 4):
                fl = -(hd["flare"] - 1.0)  # signed: boost on the +B (palm) side
            frames.append((c, nrm, binm, rr,
                           {"n": hd["finger_ring_segments"], "axis": tan.normalized(),
                            "flare": fl}))
        b1 = "mixamorig:LeftHand%s1" % fname.capitalize()
        b2 = "mixamorig:LeftHand%s2" % fname.capitalize()
        b3 = "mixamorig:LeftHand%s3" % fname.capitalize()
        ha = "mixamorig:LeftHand"
        ring_w = [{ha: 0.35, b1: 0.65}, {b1: 1.0}, {b1: 0.5, b2: 0.5},
                  {b2: 1.0}, {b2: 0.5, b3: 0.5}, {b3: 1.0}, {b3: 1.0},
                  {b3: 1.0}]

        def wfn(fi, k, a, co, ring_w=ring_w):
            return ring_w[fi]

        fr = tube(p, frames, lambda fi, k: "Skin",
                  lambda fi, k, a, co: "FINGER", wfn,
                  cap_start=False, cap_end=True)
        finger_rings[fname] = fr
    # webbing between adjacent finger bases
    order = ["index", "middle", "ring", "pinky"]
    for a_name, b_name in zip(order, order[1:]):
        ra = finger_rings[a_name][0]
        rb = finger_rings[b_name][0]
        ca = joints[a_name][0]
        cb = joints[b_name][0]
        ka = min(range(len(ra)), key=lambda k: (p.verts[ra[k]] - cb).length)
        kb = min(range(len(rb)), key=lambda k: (p.verts[rb[k]] - ca).length)
        ra1 = finger_rings[a_name][1]
        rb1 = finger_rings[b_name][1]
        ka1 = min(range(len(ra1)), key=lambda k: (p.verts[ra1[k]] - cb).length)
        kb1 = min(range(len(rb1)), key=lambda k: (p.verts[rb1[k]] - ca).length)
        p.add_face((ra[ka], rb[kb], rb1[kb1]), "Skin")
        p.add_face((ra[ka], rb1[kb1], ra1[ka1]), "Skin")
        RECORD.setdefault("webbing_tris", 0)
        RECORD["webbing_tris"] += 2
    return p, joints, wrist_ring


def mirror_part(p, rename):
    q = Part(p.name + "_mirrored")
    for v, z, w, uv in zip(p.verts, p.zones, p.weights, p.uvs):
        nw = {}
        for k2, v2 in w.items():
            nk = k2
            for a, b in rename:
                nk = nk.replace(a, b)
            nw[nk] = v2
        q.add_vert(Vector((-v.x, v.y, v.z)), z, nw, uv)
    for idxs, mat in p.faces:
        q.add_face(tuple(reversed(idxs)), mat)
    return q


print("part 2 loaded")


# ---------------------------------------------------------------- bridge
def bridge(part, ra, rb, centre, mat):
    """Triangulated band between two polar-ordered rings (indices into
    part.verts), matched by angle around `centre` (Vector). Adds faces
    only; creates no vertices."""
    def ang(i):
        v = part.verts[i] - centre
        return math.atan2(v.y, v.x)
    ua = [ang(i) for i in ra]
    ub = [ang(i) for i in rb]

    def unwrap(u):
        out = [u[0]]
        for x in u[1:]:
            y = x
            while y < out[-1] - 1e-9:
                y += 2.0 * math.pi
            out.append(y)
        return out
    pa, pb = unwrap(ua), unwrap(ub)
    pa.append(pa[0] + 2.0 * math.pi)
    pb.append(pb[0] + 2.0 * math.pi)
    na, nb = len(ra), len(rb)
    ia = ib = 0
    tris = 0
    while ia < na or ib < nb:
        nxt_a = pa[ia + 1] if ia < na else float('inf')
        nxt_b = pb[ib + 1] if ib < nb else float('inf')
        if nxt_a <= nxt_b:
            part.add_face((ra[ia % na], ra[(ia + 1) % na], rb[ib % nb]), mat)
            ia += 1
        else:
            part.add_face((ra[ia % na], rb[(ib + 1) % nb], rb[ib % nb]), mat)
            ib += 1
        tris += 1
    return tris


# ---------------------------------------------------------------- hair
def build_hair():
    style = SPEC.get("hair_style", "waves")
    p = Part("hair")
    C = Vector((0.0, 0.004, 1.585))
    R = Vector((0.080, 0.070, 0.115))

    def hw(co):
        f = sstep(1.02, 1.52, co.z)
        return {"mixamorig:Head": f, "mixamorig:Spine2": 1.0 - f}

    # scalp cap: polar grid from crown pole, front cut at the hairline
    lat_n, lon_n = 9, 20
    grid = {}
    for li in range(lat_n + 1):
        t = (math.pi * 0.58) * li / lat_n
        for kj in range(lon_n):
            a = 2.0 * math.pi * kj / lon_n
            d = Vector((math.sin(t) * math.cos(a), math.sin(t) * math.sin(a),
                        math.cos(t)))
            co = C + Vector((d.x * R.x, d.y * R.y, d.z * R.z))
            if co.y < -0.045 and co.z < 1.60:
                continue  # face opening; cut lowered 1.632 -> 1.60 by
                # D-1001 (rebuild 3): at 1.632 the front rim sat on
                # ring 5 (z 1.646), leaving an ~8 mm skin band between
                # rim and fringe top (1.640). At 1.60 the rim drops to
                # ring 7 (z 1.602), behind the fringe curtain, so the
                # cap/fringe overlap closes the band.
            grid[(li, kj)] = p.add_vert(co, "HAIR", hw(co),
                                        (kj / lon_n, li / lat_n))
    for li in range(lat_n):
        for kj in range(lon_n):
            ks = [(li, kj), (li, (kj + 1) % lon_n), (li + 1, (kj + 1) % lon_n),
                  (li + 1, kj)]
            if all(k in grid for k in ks):
                p.add_face(tuple(grid[k] for k in ks), "Hair")
    # fringe curtain: arc across the forehead, scalloped lower edge
    steps_u, steps_v = 16, 3
    prev_row = None
    for vi in range(steps_v + 1 if style != "scraped" else 0):
        row = []
        for ui in range(steps_u + 1):
            a = math.radians(-72.0 + 144.0 * ui / steps_u)
            top = Vector((math.sin(a) * 0.0735, -math.cos(a) * 0.0625 + 0.004,
                          1.640))
            if style == "hime":
                zz = 1.640 - 0.052 * (vi / steps_v)
            elif style == "bob_messy":
                zz = 1.640 - (0.042 - 0.015 * abs(math.sin(a * 3.7))) * (vi / steps_v)
            else:
                zz = 1.640 - (0.042 - 0.006 * abs(math.sin(a * 2.6))) * (vi / steps_v)
            co = Vector((top.x * (1.0 + 0.012 * vi), top.y - 0.0025 * vi, zz))
            row.append(p.add_vert(co, "HAIR", hw(co), (ui / steps_u, 0.85 + 0.05 * vi)))
        if prev_row is not None:
            for ui in range(steps_u):
                p.add_face((prev_row[ui], row[ui], row[ui + 1], prev_row[ui + 1]),
                           "Hair")
        prev_row = row
    # side locks: tapered wavy tubes framing the face, to the chest
    for s in ((1.0, -1.0) if style not in ("bob", "bob_messy", "scraped", "braid")
              else ()): 
        pts = []
        for i in range(7):
            t = i / 6.0
            if style == "hime":
                pts.append((Vector((s * (0.066 - 0.002 * t),
                                    -0.046, 1.628 - 0.52 * t)),
                            0.0155 * (1.0 - 0.5 * t)))
            elif style.startswith("ponytail"):
                pts.append((Vector((s * (0.064 - 0.006 * t),
                                    -0.044, 1.628 - 0.20 * t)),
                            0.015 * (1.0 - 0.5 * t)))
            else:
                pts.append((Vector((s * (0.064 - 0.006 * t + 0.004 * math.sin(t * 5.0)),
                                    -0.044 - 0.006 * math.sin(t * 3.0),
                                    1.628 - 0.47 * t)),
                            0.0165 * (1.0 - 0.55 * t)))
        frames = []
        for ci, (c, rr) in enumerate(pts):
            tan = (pts[min(ci + 1, 6)][0] - pts[max(ci - 1, 0)][0])
            nrm, binm = frame_at(c, tan)
            frames.append((c, nrm, binm, rr, {"n": 10, "axis": tan.normalized()}))
        tube(p, frames, lambda fi, k: "Hair", lambda fi, k, a, co: "HAIR",
             lambda fi, k, a, co: hw(co), cap_start=True, cap_end=True)
    # back shell
    rows = [(1.665, 0.052, 0.048), (1.60, 0.080, 0.070), (1.50, 0.083, 0.074),
            (1.38, 0.082, 0.074), (1.24, 0.079, 0.072), (1.10, 0.074, 0.068),
            (1.00, 0.066, 0.062)]
    if style in ("bob", "bob_messy"):
        rows = [r for r in rows if r[0] >= 1.465]
        rows.append((1.465, 0.080, 0.071))
    elif style.startswith("ponytail") or style == "braid":
        rows = [r for r in rows if r[0] >= 1.50]
    if style == "scraped":
        rows = [(z, rx * 0.96, ry * 0.96) for (z, rx, ry) in rows]
    if style == "curls":
        rows = [(z, rx * 1.10, ry * 1.10) for (z, rx, ry) in rows]
    prev = None
    for (z, rx, ry) in rows:
        row = []
        for ui in range(13):
            a = math.radians(-96.0 + 192.0 * ui / 12.0)
            # a measured from the +Y (back) axis
            co = Vector((rx * math.sin(a), 0.004 + ry * math.cos(a), z))
            row.append(p.add_vert(co, "HAIR", hw(co), (ui / 12.0, z)))
        if prev is not None:
            _mat = "HairAccent" if (SPEC.get("hair_accent") and z <= 1.475) else "Hair"
            for ui in range(12):
                p.add_face((prev[ui], prev[ui + 1], row[ui + 1], row[ui]), _mat)
        prev = row
    # back strands
    for sx in ((-0.048, -0.024, 0.0, 0.024, 0.048)
               if style not in ("bob", "bob_messy", "scraped", "braid")
               and not style.startswith("ponytail") else ()):
        pts = []
        for i in range(6):
            t = i / 5.0
            if style == "curls":
                pts.append((Vector((sx * (1.0 - 0.25 * t) + 0.016 * math.sin(t * 7.0 + sx * 40.0),
                                    0.058 + 0.016 * t, 1.635 - 0.635 * t)),
                            0.023 * (1.0 - 0.55 * t)))
            else:
                pts.append((Vector((sx * (1.0 - 0.25 * t) + 0.006 * math.sin(t * 4.0 + sx * 40.0),
                                    0.058 + 0.016 * t, 1.635 - 0.635 * t)),
                            0.019 * (1.0 - 0.55 * t)))
        frames = []
        for ci, (c, rr) in enumerate(pts):
            tan = (pts[min(ci + 1, 5)][0] - pts[max(ci - 1, 0)][0])
            nrm, binm = frame_at(c, tan)
            frames.append((c, nrm, binm, rr, {"n": 8, "axis": tan.normalized()}))
        tube(p, frames, lambda fi, k: "Hair", lambda fi, k, a, co: "HAIR",
             lambda fi, k, a, co: hw(co), cap_start=True, cap_end=True)
    if style.startswith("ponytail"):
        high = style == "ponytail_high"
        base = Vector((SPEC.get("ponytail_x", 0.0), 0.052, 1.640 if high else 1.575))
        length = 0.66 if high else 0.52
        for ox in (-0.020, 0.0, 0.020):
            pts = []
            for i in range(7):
                t = i / 6.0
                pts.append((Vector((ox * (1.0 - 0.6 * t)
                                    + 0.010 * math.sin(t * 3.0 + ox * 30.0),
                                    0.052 + 0.045 * math.sin(t * math.pi * 0.62),
                                    base.z - length * t)),
                            0.027 * (1.0 - 0.62 * t)))
            frames = []
            for ci, (c, rr) in enumerate(pts):
                tan = (pts[min(ci + 1, 6)][0] - pts[max(ci - 1, 0)][0])
                nrm, binm = frame_at(c, tan)
                frames.append((c, nrm, binm, rr,
                               {"n": 8, "axis": tan.normalized()}))
            tube(p, frames, lambda fi, k: "Hair",
                 lambda fi, k, a, co: "HAIR", lambda fi, k, a, co: hw(co),
                 cap_start=True, cap_end=True)
    if style == "braid":
        # one neat braid over the character's left shoulder: segmented
        # tube with alternating radius for the plait read
        bpts = [(Vector((0.052, 0.045, 1.615)), 0.0215),
                (Vector((0.066, 0.012, 1.490)), 0.0175),
                (Vector((0.072, -0.046, 1.345)), 0.0215),
                (Vector((0.070, -0.062, 1.190)), 0.0175),
                (Vector((0.064, -0.058, 1.045)), 0.0200)]
        bframes = []
        for ci, (c, rr) in enumerate(bpts):
            tan = (bpts[min(ci + 1, len(bpts) - 1)][0] - bpts[max(ci - 1, 0)][0])
            nrm, binm = frame_at(c, tan)
            bframes.append((c, nrm, binm, rr, {"n": 10, "axis": tan.normalized()}))
        tube(p, bframes, lambda fi, k: "Hair", lambda fi, k, a, co: "HAIR",
             lambda fi, k, a, co: hw(co), cap_start=True, cap_end=True)
    if style == "scraped":
        # low bun: squashed sphere at the back of the head
        Cb = Vector((0.0, 0.058, 1.612))
        Rb = Vector((0.034, 0.028, 0.030))
        grid = {}
        for li in range(7):
            t = math.pi * li / 6.0
            for kj in range(10):
                a = 2.0 * math.pi * kj / 10.0
                d = Vector((math.sin(t) * math.cos(a),
                            math.sin(t) * math.sin(a), math.cos(t)))
                co = Cb + Vector((d.x * Rb.x, d.y * Rb.y, d.z * Rb.z))
                grid[(li, kj)] = p.add_vert(co, "HAIR", hw(co),
                                            (kj / 10.0, li / 6.0))
        for li in range(6):
            for kj in range(10):
                ks = [(li, kj), (li, (kj + 1) % 10), (li + 1, (kj + 1) % 10),
                      (li + 1, kj)]
                p.add_face(tuple(grid[k] for k in ks), "Hair")
    RECORD["parts"]["hair"] = {"verts": len(p.verts), "faces": len(p.faces)}
    return p


def _post_scale(part):
    for i, v in enumerate(part.verts):
        part.verts[i] = Vector((v.x * RS, v.y * RS, v.z * ZS))
    return part


# ---------------------------------------------------------------- outfit
def build_outfit(g):
    # Garment kit driven by the girl's spec (garment1 / garment2).
    # Authored in the UNSCALED frame (SPEC_RAW sections); main()
    # post-scales the finished part by (RS, ZS).
    p = Part("outfit")
    gmat = g["bodice"]
    secs = []
    for (z, rx, ry, cy) in SPEC_RAW["torso_sections"]:
        if 0.955 <= z <= g.get("top", 1.36):
            secs.append((z, rx + 0.013, ry + 0.013, cy))
    secs.sort(key=lambda s: s[0])
    loft(p, secs, lambda si, k, u: gmat, None,
         lambda si, k, th, co: w_torso(co.z * ZS), cap_bottom=True)
    # the bodice must carry the torso's bust mound or the bust pokes
    # through it (same gaussian, a touch stronger to clear the apex)
    bust = SPEC_RAW["bust"]
    for i, v in enumerate(p.verts):
        f = max(0.0, -math.sin(math.atan2(v.y, v.x)))
        d = bust["amp"] * 1.12 * gauss(v.z, bust["z"], bust["sigma"]) * f * f
        if d > 0.0:
            p.verts[i] = v + Vector((0.0, -d, 0.0))
    if g.get("panel") == "bodice":
        # chest panel: curved patch from the bodice top to the sweetheart line
        steps_u, steps_v = 12, 3
        prev = None
        for vi in range(steps_v + 1):
            row = []
            for ui in range(steps_u + 1):
                a = math.radians(-78.0 + 156.0 * ui / steps_u)
                rr_x = 0.147
                rr_y = 0.096
                x = rr_x * math.sin(a)
                y = 0.002 - rr_y * math.cos(a)
                ztop = 1.445 - 0.045 * (math.cos(a) ** 2) * (1.0 if math.cos(a) > 0 else 0.25)
                z = 1.345 + (ztop - 1.345) * (vi / steps_v)
                co = Vector((x, y, z))
                row.append(p.add_vert(co, "SKIN", w_torso(z * ZS), (ui / steps_u, 0.6)))
            if prev is not None:
                for ui in range(steps_u):
                    p.add_face((prev[ui], prev[ui + 1], row[ui + 1], row[ui]), gmat)
            prev = row
    if g.get("panel") == "apron":
        steps_u, steps_v = 10, 3
        prev = None
        for vi in range(steps_v + 1):
            row = []
            for ui in range(steps_u + 1):
                a = math.radians(-58.0 + 116.0 * ui / steps_u)
                x = 0.152 * math.sin(a)
                y = 0.002 - 0.099 * math.cos(a)
                z = 0.99 + (1.295 - 0.99) * (vi / steps_v)
                co = Vector((x, y, z))
                row.append(p.add_vert(co, "SKIN", w_torso(z * ZS), (ui / steps_u, 0.5)))
            if prev is not None:
                for ui in range(steps_u):
                    p.add_face((prev[ui], prev[ui + 1], row[ui + 1], row[ui]), "Apron")
            prev = row
    if g.get("collar") == "lace":
        # lace collar band with a scalloped lower edge
        collar_secs = [(1.416, 0.0565, 0.0515, 0.002), (1.446, 0.0495, 0.0455, 0.002)]
        crings = loft(p, collar_secs, lambda si, k, u: "Lace", None,
                      lambda si, k, th, co: w_torso(co.z * ZS))
        for k, vi in enumerate(crings[0]):
            th = 2.0 * math.pi * k / len(crings[0])
            v = p.verts[vi]
            p.verts[vi] = Vector((v.x, v.y, v.z + 0.0045 * abs(math.sin(4.0 * th))))
    if g.get("collar") in ("turtle", "scrub"):
        loft(p, [(1.398, 0.0545, 0.0495, 0.002), (1.450, 0.0505, 0.0455, 0.002)],
             lambda si, k, u: g.get("collar_mat", gmat), None,
             lambda si, k, th, co: w_torso(co.z * ZS))
    if g.get("skirt"):
        # skirt: outer loft + inner cone, joined at hem and waist
        lenf = g.get("skirt_len", 1.0)
        sk = [(1.03, 0.158, 0.092), (0.90, 0.188, 0.108), (0.70, 0.218, 0.128),
              (0.50, 0.248, 0.143), (0.30, 0.273, 0.158), (0.12, 0.298, 0.173)]
        sk = [(1.03 - (1.03 - z) * lenf, rx, ry) for (z, rx, ry) in sk]

        def skirt_w(si, k, th, co):
            legw = (1.0 - sstep(0.18, 0.98, co.z)) * 0.55
            sidef = max(-1.0, min(1.0, co.x / 0.10))
            w = {"mixamorig:Hips": max(0.0, 1.0 - legw)}
            if legw > 0.0:
                w["mixamorig:LeftUpLeg"] = legw * max(0.0, sidef)
                w["mixamorig:RightUpLeg"] = legw * max(0.0, -sidef)
                w["mixamorig:Hips"] += legw * (1.0 - abs(sidef))
            return w

        outer = loft(p, [(z, rx, ry, 0.002) for (z, rx, ry) in sk],
                     lambda si, k, u: g["skirt"], None, skirt_w)
        n_before = len(p.verts)
        inner = loft(p, [(z + 0.012, rx * 0.93, ry * 0.93, 0.002)
                         for (z, rx, ry) in sk],
                     lambda si, k, u: g["skirt"], None, skirt_w)
        inner_faces = [i for i, (idxs, m) in enumerate(p.faces)
                       if all(v2 >= n_before for v2 in idxs)]
        for fi in inner_faces:
            idxs, m = p.faces[fi]
            p.faces[fi] = (tuple(reversed(idxs)), m)
        bridge(p, outer[0], inner[0], Vector((0.0, 0.002, sk[0][0])), g["skirt"])
        bridge(p, outer[-1], inner[-1], Vector((0.0, 0.002, sk[-1][0])), g["skirt"])
    # sleeves along the arm paths
    arm = SPEC_RAW["arm"]
    smode = g.get("sleeves", "long")
    if smode != "none":
        smat = g.get("sleeve_mat", gmat)
        for sgn, side in ((1.0, "Left"), (-1.0, "Right")):
            S = Vector((sgn * arm["shoulder"][0], arm["shoulder"][1], arm["shoulder"][2]))
            E = Vector((sgn * arm["elbow"][0], arm["elbow"][1], arm["elbow"][2]))
            W = Vector((sgn * arm["wrist"][0], arm["wrist"][1], arm["wrist"][2]))
            pts = []
            for i in range(5):
                t = i / 4.0
                if t < 0.5:
                    c = S.lerp(E, t * 2.0)
                else:
                    c = E.lerp(W, t * 2.0 - 1.0)
                pts.append(c + Vector((0.0, 0.0, 0.012)) if i == 0 else c)
            rads = [0.066, 0.058, 0.049, 0.042, 0.038]
            if smode == "short":
                pts, rads = pts[:3], rads[:3]
            frames = []
            for ci, c in enumerate(pts):
                tan = (pts[min(ci + 1, len(pts) - 1)] - pts[max(ci - 1, 0)])
                nrm, binm = frame_at(c, tan)
                frames.append((c, nrm, binm, rads[ci],
                               {"n": 12, "axis": tan.normalized()}))
            fa = "mixamorig:%sForeArm" % side
            ar = "mixamorig:%sArm" % side
            sh = "mixamorig:%sShoulder" % side
            rw = [{sh: 0.6, "mixamorig:Spine2": 0.4}, {ar: 1.0},
                  {ar: 0.5, fa: 0.5}, {fa: 1.0}, {fa: 0.6, "mixamorig:%sHand" % side: 0.4}]
            tube(p, frames, lambda fi, k: smat,
                 lambda fi, k, a, co: "SKIN", lambda fi, k, a, co: rw[fi],
                 cap_start=True, cap_end=(smode == "short"))
    if g.get("glasses"):
        fc = SPEC_RAW["face"]
        ex, ez = fc["eye_x"], fc["eye_z"]
        hw_ = {"mixamorig:Head": 1.0}
        for s in (1.0, -1.0):
            cx = s * ex
            ring_o, ring_i = [], []
            for k in range(14):
                a = 2.0 * math.pi * k / 14.0
                ring_o.append(p.add_vert(Vector((cx + 0.0225 * math.cos(a), -0.0585,
                                                 ez + 0.0225 * math.sin(a))),
                                         "SKIN", hw_, (0.5, 0.5)))
                ring_i.append(p.add_vert(Vector((cx + 0.0198 * math.cos(a), -0.0585,
                                                 ez + 0.0198 * math.sin(a))),
                                         "SKIN", hw_, (0.5, 0.5)))
            for k in range(14):
                k2 = (k + 1) % 14
                p.add_face((ring_o[k], ring_o[k2], ring_i[k2], ring_i[k]),
                           "Glasses")
            # temple strip back to the ear
            t0 = p.add_vert(Vector((cx + s * 0.0215, -0.0570, ez + 0.0032)),
                            "SKIN", hw_, (0.5, 0.5))
            t1 = p.add_vert(Vector((cx + s * 0.0215, -0.0570, ez - 0.0032)),
                            "SKIN", hw_, (0.5, 0.5))
            e0 = p.add_vert(Vector((s * 0.069, -0.004, ez + 0.0032)),
                            "SKIN", hw_, (0.5, 0.5))
            e1 = p.add_vert(Vector((s * 0.069, -0.004, ez - 0.0032)),
                            "SKIN", hw_, (0.5, 0.5))
            p.add_face((t0, e0, e1, t1), "Glasses")
        b0 = p.add_vert(Vector((-ex + 0.0198, -0.0585, ez + 0.004)), "SKIN",
                        hw_, (0.5, 0.5))
        b1 = p.add_vert(Vector((ex - 0.0198, -0.0585, ez + 0.004)), "SKIN",
                        hw_, (0.5, 0.5))
        b2 = p.add_vert(Vector((-ex + 0.0198, -0.0585, ez - 0.004)), "SKIN",
                        hw_, (0.5, 0.5))
        b3 = p.add_vert(Vector((ex - 0.0198, -0.0585, ez - 0.004)), "SKIN",
                        hw_, (0.5, 0.5))
        p.add_face((b0, b1, b3, b2), "Glasses")
    if g.get("jewellery"):
        # pendant: bead arc + gem octahedron (Spine2)
        for i in range(9):
            t = i / 8.0
            a = math.radians(-52.0 + 104.0 * t)
            co = Vector((0.105 * math.sin(a), -0.040 - 0.058 * math.cos(a),
                         1.415 - 0.115 * math.cos(a)))
            b0 = len(p.verts)
            for li in range(3):
                tt = math.pi * li / 2
                rr = 0.0028 * math.sin(tt)
                for kj in range(6):
                    aa = 2.0 * math.pi * kj / 6
                    p.add_vert(co + Vector((rr * math.cos(aa), rr * math.sin(aa),
                                            0.0028 * math.cos(tt))),
                               "SKIN", {"mixamorig:Spine2": 1.0}, (0.5, 0.5))
            for li in range(2):
                for kj in range(6):
                    a0 = b0 + li * 6 + kj
                    a1 = b0 + li * 6 + (kj + 1) % 6
                    b1 = b0 + (li + 1) * 6 + kj
                    b2 = b0 + (li + 1) * 6 + (kj + 1) % 6
                    p.add_face((a0, a1, b2, b1), gmat)

        def octa(centre, r_xy, h, mat, weights):
            top = p.add_vert(centre + Vector((0, 0, h)), "SKIN", weights, (0.5, 0.5))
            bot = p.add_vert(centre + Vector((0, 0, -h)), "SKIN", weights, (0.5, 0.5))
            ring = []
            for kj in range(4):
                a = math.pi / 4 + kj * math.pi / 2
                ring.append(p.add_vert(
                    centre + Vector((r_xy * math.cos(a), r_xy * math.sin(a), 0.0)),
                    "SKIN", weights, (0.5, 0.5)))
            for kj in range(4):
                kn = (kj + 1) % 4
                p.add_face((top, ring[kn], ring[kj]), mat)
                p.add_face((bot, ring[kj], ring[kn]), mat)

        octa(Vector((0.0, -0.104, 1.298)), 0.0095, 0.0145, "Gem",
             {"mixamorig:Spine2": 1.0})
        for s in (1.0, -1.0):
            octa(Vector((s * 0.0715, -0.002, 1.546)), 0.0058, 0.0105, "Gem",
                 {"mixamorig:Head": 1.0})
        # ---- cast accessories (Torogao models 2026-11-04 extension) ----
    def _sphere(centre, radii, mat, weights, n_lat=5, n_lon=8):
        b0 = len(p.verts)
        grid = {}
        for li in range(n_lat + 1):
            t = math.pi * li / n_lat
            for kj in range(n_lon):
                a = 2.0 * math.pi * kj / n_lon
                d = Vector((math.sin(t) * math.cos(a), math.sin(t) * math.sin(a),
                            math.cos(t)))
                co = centre + Vector((d.x * radii[0], d.y * radii[1], d.z * radii[2]))
                grid[(li, kj)] = p.add_vert(co, "SKIN", weights, (kj / n_lon, li / n_lat))
        for li in range(n_lat):
            for kj in range(n_lon):
                ks = [(li, kj), (li, (kj + 1) % n_lon), (li + 1, (kj + 1) % n_lon),
                      (li + 1, kj)]
                p.add_face(tuple(grid[k] for k in ks), mat)

    _head_w = {"mixamorig:Head": 1.0}
    if g.get("cow_set"):
        for s in (1.0, -1.0):
            _sphere(Vector((s * 0.054, 0.002, 1.652)), (0.021, 0.009, 0.013),
                    "CowEar", _head_w)
            _cone = []
            for ci, (cc, rr) in enumerate([
                    (Vector((s * 0.036, 0.004, 1.660)), 0.0075),
                    (Vector((s * 0.044, 0.006, 1.682)), 0.0045),
                    (Vector((s * 0.050, 0.008, 1.700)), 0.0008)]):
                tan = Vector((s * 0.2, 0.03, 1.0))
                nrm, binm = frame_at(cc, tan)
                _cone.append((cc, nrm, binm, rr, {"n": 8, "axis": tan.normalized()}))
            tube(p, _cone, lambda fi, k: "Horn", lambda fi, k, a, co: "SKIN",
                 lambda fi, k, a, co: _head_w, cap_start=True, cap_end=True)
        for i in range(9):
            a = math.radians(-64.0 + 128.0 * i / 8.0)
            _sphere(Vector((0.066 * math.sin(a), -0.0565 * math.cos(a) - 0.001,
                            1.640 + 0.004 * math.cos(a))),
                    (0.0085, 0.006, 0.0075), "Apron", _head_w, 4, 6)
        loft(p, [(1.412, 0.0575, 0.0525, 0.002), (1.442, 0.0515, 0.0475, 0.002)],
             lambda si, k, u: "CollarBell", None,
             lambda si, k, th, co: w_torso(co.z * ZS))
        _sphere(Vector((0.0, -0.066, 1.372)), (0.0135, 0.011, 0.0155), "Gold",
                {"mixamorig:Spine2": 1.0}, 6, 10)
    if g.get("collar_band"):
        loft(p, [(1.408, 0.0585, 0.0535, 0.002), (1.444, 0.0520, 0.0480, 0.002)],
             lambda si, k, u: "Collar", None,
             lambda si, k, th, co: w_torso(co.z * ZS))
    if g.get("mala"):
        for i in range(13):
            t = i / 12.0
            a = math.radians(-56.0 + 112.0 * t)
            co = Vector((0.112 * math.sin(a), -0.042 - 0.062 * math.cos(a),
                         1.418 - 0.175 * math.cos(a)))
            _sphere(co, (0.0048, 0.0048, 0.0048), "Mala",
                    {"mixamorig:Spine2": 1.0}, 3, 6)
        _sphere(Vector((0.0, -0.108, 1.240)), (0.008, 0.007, 0.010), "Mala",
                {"mixamorig:Spine2": 1.0}, 4, 8)
    if g.get("blindfold"):
        prev = None
        for vi in range(3):
            row = []
            for ui in range(17):
                a = math.radians(-82.0 + 164.0 * ui / 16.0)
                co = Vector((0.0735 * math.sin(a), -0.0615 * math.cos(a),
                             1.578 + (vi - 1) * 0.0115))
                row.append(p.add_vert(co, "SKIN", _head_w, (ui / 16.0, 0.5)))
            if prev is not None:
                for ui in range(16):
                    p.add_face((prev[ui], prev[ui + 1], row[ui + 1], row[ui]),
                               "Blindfold")
            prev = row
    RECORD["parts"]["outfit"] = {"verts": len(p.verts), "faces": len(p.faces)}
    return p



# ---------------------------------------------------------------- morphs
def compute_morphs(body, heart_targets):
    fc = SPEC["face"]
    ex, ez = fc["eye_x"], fc["eye_z"]
    names = SPEC["morphs"]
    out = {n: [Vector((0, 0, 0))] * len(body.verts) for n in names}
    maxd = {n: 0.0 for n in names}

    def put(name, i, d):
        out[name][i] = out[name][i] + d
        if d.length > maxd[name]:
            maxd[name] = d.length

    for i, v in enumerate(body.verts):
        z = body.zones[i]
        if z in ("LID_U_L", "LID_U_R", "LASH_U_L", "LASH_U_R",
                 "LID_L_L", "LID_L_R", "LASH_D_L", "LASH_D_R"):
            side = "L" if z.endswith("_L") else "R"
            s = 1.0 if side == "L" else -1.0
            lx = v.x - s * ex
            wf = math.exp(-((lx / 0.020) ** 2) - (((v.z - ez) / 0.024) ** 2))
            inner = math.exp(-(((abs(v.x) - 0.006) / 0.014) ** 2)
                             - (((v.z - ez) / 0.014) ** 2))
            up = z.startswith(("LID_U", "LASH_U"))
            # Sculpted closed contour (the corpus construction: the
            # closed-lid shape is sculpted INTO the morph): lid verts
            # FOLD toward the margin arc, landing on the eyeball
            # sphere's front surface offset proud — a constant
            # translation slides behind the eyeball, and a tight
            # falloff never reaches the coarse shell's upper band.
            cy_e = fc["eyeball_centre_y"]
            r_e = fc["eyeball_r"]

            def sphere_front_y(lxv, zz, proud):
                rr2 = r_e * r_e - lxv * lxv - (zz - ez) ** 2
                return cy_e - math.sqrt(max(rr2, 0.0000004)) - proud

            fx = math.exp(-((lx / 0.024) ** 2))
            margin_z = ez - 0.0105 + 0.004 * (lx / 0.016) ** 2
            # The closed lid is a DOME proud of the eyeball's equatorial
            # bulge along the view axis: targets sit at a constant
            # forward depth, not on the sphere's surface, whose edges
            # fall behind the bulge. The dome depth is DERIVED from the
            # (radially scaled) eyeball — sphere front minus a 1.8 mm
            # proud offset; a fixed literal leaks at radial scale 1.05
            # (Valentina/Zuzana first fleet builds, white occlusion
            # 0.35/0.38; the derived form reproduces the pilot's
            # -0.0560 exactly at scale 1.0).
            dome_y = cy_e - r_e - 0.0018
            if z.startswith("LASH_U"):
                zt = margin_z
                close_d = Vector((0.0, dome_y - 0.0008 - v.y, zt - v.z)) * fx
            elif up:
                h = max(0.0, v.z - ez)
                t_h = max(0.0, min(1.0, 1.0 - h / 0.034))
                zt = ez + h * (1.0 - 0.97 * t_h) - 0.0105 * t_h \
                    + 0.004 * (lx / 0.016) ** 2 * t_h
                close_d = Vector((0.0, dome_y - v.y, zt - v.z)) * (t_h * fx)
            else:
                zt = ez - 0.0085 + 0.003 * (lx / 0.016) ** 2
                close_d = Vector((0.0, dome_y + 0.0010 - v.y, zt - v.z)) * fx
            put("Fac_Eye_Close", i, close_d)
            if side == "L":
                put("Fac_Eye_L_Wink", i, close_d)
                put("Fac_Eye_L_Open", i,
                    (Vector((0, -0.0012, 0.0052)) if up else Vector((0, 0, -0.0016))) * wf)
            else:
                put("Fac_Eye_R_Wink", i, close_d)
                put("Fac_Eye_R_Open", i,
                    (Vector((0, -0.0012, 0.0052)) if up else Vector((0, 0, -0.0016))) * wf)
            put("Fac_Eye_HalfClose", i, close_d * 0.5)
            if up:
                put("Fac_Eye_Sad", i, Vector((0, 0, -0.0045 * inner + 0.0015 * (1 - inner))))
                put("Fac_Eye_Angry", i, Vector((0, 0, -0.006 * (0.4 + 0.6 * inner))))
            else:
                put("Fac_Eye_LowlidUp", i, Vector((0, 0, 0.0052)) * wf)
        if z in ("EYE_S", "EYE_I", "PUPIL", "HEART"):
            put("Fac_Eye_MidUp", i, Vector((0, 0, 0.0034)))
            put("Fac_Eye_MidDown", i, Vector((0, 0, -0.0034)))
        if z == "PUPIL":
            c = Vector((ex if v.x > 0 else -ex, fc["eyeball_centre_y"] - 0.0130, ez))
            put("Fac_Pupil_Heart", i, (c - v) * 0.88)
        if z == "HEART" and i in heart_targets:
            put("Fac_Pupil_Heart", i, heart_targets[i] - v)
        if z.startswith("BROW_"):
            inner = max(0.0, 1.0 - (abs(v.x) - 0.011) / 0.041)
            put("Fac_Ebr_Up", i, Vector((0, 0, 0.0060)))
            put("Fac_Ebr_Down", i, Vector((0, -0.0008, -0.0052)))
            put("Fac_Ebr_Angry", i, Vector((0, 0, -0.0075 * inner + 0.0022 * (1 - inner))))
            put("Fac_Ebr_Sad", i, Vector((0, 0, 0.0062 * inner - 0.0020 * (1 - inner))))
            put("Fac_Ebr_Relax", i, Vector((0, 0, 0.0018)))
        if z in ("LIP", "MOUTH_IN", "TEETH"):
            cf = sstep(0.006, 0.016, abs(v.x))
            nf = 1.0 - cf
            sgn = 1.0 if v.x > 0 else -1.0
            upper = v.z > fc["mouth_z"]
            if z == "TEETH":
                scale = 0.25
            elif z == "MOUTH_IN":
                scale = 0.55
            else:
                scale = 1.0
            jd = -0.0092 * (1 - 0.45 * cf) * scale if not upper else 0.0026 * scale
            put("Fac_Mth_Aa", i, Vector((0, 0, jd)))
            put("Fac_Mth_Ii", i, Vector((sgn * 0.0058 * cf * scale, 0.0012 * scale,
                                         (0.0012 if upper else -0.0012) * scale)))
            put("Fac_Mth_Uu", i, Vector((-sgn * 0.0038 * cf * scale, -0.0042 * scale,
                                         (0.0018 if upper else -0.0018) * scale)))
            put("Fac_Mth_Ee", i, Vector((sgn * 0.0038 * cf * scale, 0.0,
                                         (0.0020 if upper else -0.0020) * scale)))
            put("Fac_Mth_Oo", i, Vector((-sgn * 0.0020 * cf * scale, -0.0050 * scale,
                                         (0.0034 if upper else -0.0034) * scale)))
            put("Fac_Mth_Talk", i, Vector((sgn * 0.0026 * cf * scale, 0, jd * 0.55)))
            put("Fac_Mth_Laugh", i, Vector((sgn * 0.0048 * cf * scale, 0,
                                            (0.0030 * scale if upper else -0.0120 * (1 - 0.4 * cf) * scale)
                                            + (0.0038 * cf * scale if not upper else 0))))
            put("Fac_Mth_Shout", i, Vector((sgn * 0.0030 * cf * scale, 0,
                                            (0.0042 if upper else -0.0135) * scale)))
            put("Fac_Mth_Triangle", i, Vector((0, -0.0022 * nf * scale,
                                               -0.0042 * cf * scale)))
            put("Fac_Mth_Smile", i, Vector((sgn * 0.0028 * cf * scale, 0,
                                            0.0046 * cf * scale)))
            put("Fac_Mth_Open", i, Vector((0, 0,
                                           (0.0020 if upper else -0.0068 * (1 - 0.4 * cf)) * scale)))
            if v.x > 0.006:
                put("Fac_Mth_L_Up", i, Vector((0, 0, 0.0042 * cf * scale)))
                put("Fac_Mth_L_Down", i, Vector((0, 0, -0.0042 * cf * scale)))
                put("Fac_Mth_L_In", i, Vector((-0.0034 * cf * scale, 0, 0)))
                put("Fac_Mth_L_Out", i, Vector((0.0034 * cf * scale, 0, 0)))
            if v.x < -0.006:
                put("Fac_Mth_R_Up", i, Vector((0, 0, 0.0042 * cf * scale)))
                put("Fac_Mth_R_Down", i, Vector((0, 0, -0.0042 * cf * scale)))
                put("Fac_Mth_R_In", i, Vector((0.0034 * cf * scale, 0, 0)))
                put("Fac_Mth_R_Out", i, Vector((-0.0034 * cf * scale, 0, 0)))
    # forehead skin joins the brow channels at 0.35 falloff
    for i, v in enumerate(body.verts):
        if body.zones[i] == "SKIN" and 1.594 * ZS <= v.z <= 1.622 * ZS \
                and 0.008 <= abs(v.x) <= 0.056 and v.y < -0.040:
            inner = max(0.0, 1.0 - (abs(v.x) - 0.011) / 0.041)
            put("Fac_Ebr_Up", i, Vector((0, 0, 0.0021)))
            put("Fac_Ebr_Down", i, Vector((0, 0, -0.0018)))
            put("Fac_Ebr_Angry", i, Vector((0, 0, -0.0026 * inner)))
            put("Fac_Ebr_Sad", i, Vector((0, 0, 0.0022 * inner)))
    RECORD["morph_max_displacement_m"] = {n: round(maxd[n], 5) for n in names}
    return out


print("part 3 loaded")


# ---------------------------------------------------------------- assembly
import hashlib  # noqa: E402


def uv_hash(part):
    h = hashlib.sha256()
    for (u, v) in part.uvs:
        h.update(("%.6f,%.6f;" % (u, v)).encode())
    return h.hexdigest()


def bone_table(joints_L, joints_R):
    B = []

    def add(n, h, t, par, raw=False):
        if raw:  # already in scaled space (finger joints from build_hand)
            B.append((n, Vector(h), Vector(t), par))
        else:
            B.append((n, Vector((h[0] * RS, h[1] * RS, h[2] * ZS)),
                      Vector((t[0] * RS, t[1] * RS, t[2] * ZS)), par))

    add("mixamorig:Hips", (0, 0, 0.930), (0, 0, 1.005), None)
    add("mixamorig:Spine", (0, 0, 1.005), (0, 0, 1.105), "mixamorig:Hips")
    add("mixamorig:Spine1", (0, 0, 1.105), (0, 0, 1.225), "mixamorig:Spine")
    add("mixamorig:Spine2", (0, 0, 1.225), (0, 0, 1.415), "mixamorig:Spine1")
    add("mixamorig:Neck", (0, 0, 1.435), (0, 0, 1.500), "mixamorig:Spine2")
    add("mixamorig:Head", (0, 0, 1.500), (0, 0, 1.680), "mixamorig:Neck")
    arm = SPEC_RAW["arm"]
    for s, nm in ((1.0, "Left"), (-1.0, "Right")):
        fc = SPEC_RAW["face"]
        add("mixamorig:%sEye" % nm, (s * 0.0325, -0.0414, 1.578),
            (s * 0.0325, -0.075, 1.578), "mixamorig:Head")
        S = (s * arm["shoulder"][0], arm["shoulder"][1], arm["shoulder"][2])
        E = (s * arm["elbow"][0], arm["elbow"][1], arm["elbow"][2])
        W = (s * arm["wrist"][0], arm["wrist"][1], arm["wrist"][2])
        add("mixamorig:%sShoulder" % nm, S,
            (s * arm["shoulder"][0] + s * 0.144, 0.0, 1.398), "mixamorig:Spine2")
        add("mixamorig:%sArm" % nm,
            (s * arm["shoulder"][0] + s * 0.144, 0.0, 1.398), E,
            "mixamorig:%sShoulder" % nm)
        add("mixamorig:%sForeArm" % nm, E, W, "mixamorig:%sArm" % nm)
        add("mixamorig:%sHand" % nm, W, (s * 0.290, 0.012, 0.790),
            "mixamorig:%sForeArm" % nm)
        joints = joints_L if s > 0 else joints_R
        for fname, cap in (("thumb", "Thumb"), ("index", "Index"),
                           ("middle", "Middle"), ("ring", "Ring"),
                           ("pinky", "Pinky")):
            js = joints[fname]
            for bi in range(3):
                par = "mixamorig:%sHand" % nm if bi == 0 else \
                    "mixamorig:%sHand%s%d" % (nm, cap, bi)
                add("mixamorig:%sHand%s%d" % (nm, cap, bi + 1),
                    tuple(js[bi]), tuple(js[bi + 1]), par, raw=True)
        add("mixamorig:%sUpLeg" % nm, (s * 0.088, 0, 0.885), (s * 0.096, 0, 0.475),
            "mixamorig:Hips")
        add("mixamorig:%sLeg" % nm, (s * 0.096, 0, 0.475), (s * 0.100, 0.004, 0.095),
            "mixamorig:%sUpLeg" % nm)
        add("mixamorig:%sFoot" % nm, (s * 0.100, 0.004, 0.095),
            (s * 0.100, -0.055, 0.040), "mixamorig:%sLeg" % nm)
        add("mixamorig:%sToeBase" % nm, (s * 0.100, -0.055, 0.040),
            (s * 0.100, -0.155, 0.028), "mixamorig:%sFoot" % nm)
    return B


def _srgb2lin(c):
    return c / 12.92 if c <= 0.04045 else ((c + 0.055) / 1.055) ** 2.4


def make_materials():
    # SPEC palette values are sRGB intent; Blender works in linear.
    mats = {}
    for name, rgba in SPEC["palette"].items():
        lin = tuple(_srgb2lin(c) for c in rgba[:3]) + (rgba[3],)
        m = bpy.data.materials.new(name)
        m.diffuse_color = lin
        m.use_nodes = True
        bsdf = m.node_tree.nodes["Principled BSDF"]
        bsdf.inputs["Base Color"].default_value = lin
        bsdf.inputs["Roughness"].default_value = 0.85
        if name in ("Hair", "Lace"):
            m.use_backface_culling = False
        mats[name] = m
    heart_lin = tuple(_srgb2lin(c) for c in (0.85, 0.25, 0.55)) + (1.0,)
    heart = bpy.data.materials.new("Heart")
    heart.diffuse_color = heart_lin
    heart.use_nodes = True
    heart.node_tree.nodes["Principled BSDF"].inputs["Base Color"].default_value = \
        heart_lin
    mats["Heart"] = heart
    return mats


def make_object(part, name, mats, morphs=None):
    me = bpy.data.meshes.new(name)
    me.from_pydata([tuple(v) for v in part.verts], [],
                   [tuple(idxs) for idxs, _ in part.faces])
    me.update()
    # Factory Cure A -- welded emission (Maren-vs-ZZZ census
    # 2026-12-25, rows 1 + 9). The Part accumulator's topology is
    # welded (lofts/tubes share ring vertices), but with flat
    # shading the glTF exporter must split every vertex per face
    # to carry per-face normals, fragmenting the export into
    # thousands of single-face components (hair: 4,526 components
    # for 8,820 triangles; garments: 9,301-18,141). Smooth shading
    # lets the exporter keep the accumulator's shared vertices;
    # the export then splits only at genuine seams (material,
    # UV, skinning), which is the reference construction's class
    # (tens of shells per system).
    for poly in me.polygons:
        poly.use_smooth = True
    order = []
    for _, m in part.faces:
        if m not in order:
            order.append(m)
    for m in order:
        me.materials.append(mats[m])
    midx = {m: i for i, m in enumerate(order)}
    for poly, (_, m) in zip(me.polygons, part.faces):
        poly.material_index = midx[m]
    uvl = me.uv_layers.new(name="UVMap")
    for loop in me.loops:
        uvl.data[loop.index].uv = part.uvs[loop.vertex_index]
    # Per-corner palette colours. The GLB export collapses each skinned
    # mesh to a single material + COLOR_0: glTFast's bone-weight job
    # throws on multi-primitive skinned meshes (Unity gate evidence).
    # The .blend keeps the full material assignment; COLOR_0 carries
    # the same flat palette in the interchange file.
    colmap = {}
    for cname, rgba in SPEC["palette"].items():
        colmap[cname] = tuple(_srgb2lin(c) for c in rgba[:3]) + (rgba[3],)
    colmap["Heart"] = tuple(_srgb2lin(c) for c in (0.85, 0.25, 0.55)) + (1.0,)
    cat = me.color_attributes.new(name="Col", type='FLOAT_COLOR',
                                  domain='CORNER')
    for poly in me.polygons:
        c = colmap[part.faces[poly.index][1]]
        for li in range(poly.loop_start, poly.loop_start + poly.loop_total):
            cat.data[li].color = c
    me.color_attributes.active_color = cat
    ob = bpy.data.objects.new(name, me)
    bpy.context.collection.objects.link(ob)
    groups = {}
    for i, w in enumerate(part.weights):
        tot = sum(w.values())
        if tot > 0.0 and abs(tot - 1.0) > 1e-6:
            w = {k: v / tot for k, v in w.items()}  # normalize to unit sum
        for bone, wt in w.items():
            if wt > 0.0:
                groups.setdefault(bone, []).append((i, wt))
    for bone, lst in groups.items():
        vg = ob.vertex_groups.new(name=bone)
        for i, wt in lst:
            vg.add([i], wt, 'REPLACE')
    if morphs:
        ob.shape_key_add(name="Basis")
        for mname in SPEC["morphs"]:
            # from_mix=False: initialize from the basis, never from the
            # current key mix (a mix copy at value 1.0 compounds every
            # earlier key into the new one — exponential blowup).
            kb = ob.shape_key_add(name=mname, from_mix=False)
            kb.value = 0.0
            deltas = morphs[mname]
            for i, d in enumerate(deltas):
                if d.length_squared > 0.0:
                    kb.data[i].co = part.verts[i] + d
    return ob


continuous_neck_band(SPEC)


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    workdir = argv[0]
    torso, torso_rings = build_torso()
    neck_body_ring = torso_rings[0]
    uv_torso_pre = uv_hash(torso)
    torso_n = len(torso.verts)
    head, heart_targets, neck_head_ring = build_head()
    uv_head_pre = uv_hash(head)
    head_n = len(head.verts)
    body = torso
    off_h = len(body.verts)
    body.merge(head)
    tris = bridge(body, neck_body_ring, [off_h + i for i in neck_head_ring],
                  Vector((0.0, 0.002, 1.452)), "Skin")
    RECORD["welds"] = {"neck_bridge_tris": tris}
    pelvis = build_pelvis_legs()
    body.merge(pelvis)
    arm_spec = SPEC["arm"]
    hand_joints = {}
    for sgn, side in ((1.0, "Left"), (-1.0, "Right")):
        arm_part, wrist_ring_local, _bw = build_arm(sgn, side)
        off_a = len(body.verts)
        body.merge(arm_part)
        wrist_arm = [off_a + i for i in wrist_ring_local]
        W = Vector((sgn * arm_spec["wrist"][0], arm_spec["wrist"][1],
                    arm_spec["wrist"][2]))
        if sgn > 0:
            hand_part, joints, wrist_hand_local = build_hand(sgn, W)
            hand_joints["Left"] = joints
        else:
            hand_part, joints, wrist_hand_local = _RIGHT_HAND[0], _RIGHT_HAND[1], _RIGHT_HAND[2]
            hand_joints["Right"] = joints
        off_hd = len(body.verts)
        body.merge(hand_part)
        wrist_hand = [off_hd + i for i in wrist_hand_local]
        t2 = bridge(body, wrist_arm, wrist_hand, W, "Skin")
        RECORD["welds"]["wrist_%s_bridge_tris" % side] = t2
        RECORD["welds"]["wrist_%s_ring_verts" % side] = (len(wrist_arm), len(wrist_hand))
    # UV protection verification: head + torso UVs unchanged by the welds
    uv_torso_post = uv_hash(Part("x"))  # placeholder replaced below
    h = hashlib.sha256()
    for (u, v) in body.uvs[:torso_n]:
        h.update(("%.6f,%.6f;" % (u, v)).encode())
    uv_torso_post = h.hexdigest()
    h = hashlib.sha256()
    for (u, v) in body.uvs[off_h:off_h + head_n]:
        h.update(("%.6f,%.6f;" % (u, v)).encode())
    uv_head_post = h.hexdigest()
    RECORD["uv_protection"] = {
        "torso_pre": uv_torso_pre, "torso_post": uv_torso_post,
        "torso_unchanged": uv_torso_pre == uv_torso_post,
        "head_pre": uv_head_pre, "head_post": uv_head_post,
        "head_unchanged": uv_head_pre == uv_head_post,
    }
    heart_shifted = {off_h + i: v for i, v in heart_targets.items()}
    morphs = compute_morphs(body, heart_shifted)
    hair = _post_scale(build_hair())
    outfit = _post_scale(build_outfit(SPEC["garment1"]))
    outfit_end = _post_scale(build_outfit(SPEC["garment2"]))
    RECORD["z_scale"] = ZS
    RECORD["radial_scale"] = RS
    RECORD["body"] = {"verts": len(body.verts), "faces": len(body.faces)}
    # ---- bpy scene
    bpy.ops.wm.read_factory_settings(use_empty=True)
    mats = make_materials()
    body_ob = make_object(body, NAME + "_Body", mats, morphs)
    hair_ob = make_object(hair, NAME + "_Hair", mats)
    outfit_ob = make_object(outfit, NAME + "_Outfit", mats)
    outfit_end_ob = make_object(outfit_end, NAME + "_OutfitEnd", mats)
    bones = bone_table(hand_joints["Left"], hand_joints["Right"])
    RECORD["bones"] = len(bones)
    arm_data = bpy.data.armatures.new("Armature")
    arm_ob = bpy.data.objects.new("Armature", arm_data)
    bpy.context.collection.objects.link(arm_ob)
    bpy.context.view_layer.objects.active = arm_ob
    bpy.ops.object.mode_set(mode='EDIT')
    for (n, hvec, tvec, par) in bones:
        eb = arm_data.edit_bones.new(n)
        eb.head = hvec
        eb.tail = tvec
        if par:
            eb.parent = arm_data.edit_bones[par]
    bpy.ops.object.mode_set(mode='OBJECT')
    for ob in (body_ob, hair_ob, outfit_ob, outfit_end_ob):
        ob.parent = arm_ob
        mod = ob.modifiers.new(name="Armature", type='ARMATURE')
        mod.object = arm_ob
    # ---- posed weld-continuity measurement
    strain = posed_strain(body_ob, body, arm_ob)
    RECORD["posed_strain_max"] = strain
    blend_path = os.path.join(workdir, NAME.lower() + ".blend")
    bpy.ops.wm.save_as_mainfile(filepath=blend_path)
    # GLB: collapse each skinned mesh to ONE material (COLOR_0 carries
    # the palette) — in-memory only, after the .blend is saved, because
    # glTFast's bone-weight job fails on multi-primitive skinned meshes.
    vc_mat = bpy.data.materials.new("ExportVC")
    vc_mat.use_nodes = True
    for ob in (body_ob, outfit_ob, outfit_end_ob):
        ob.data.materials.clear()
        ob.data.materials.append(vc_mat)
        for poly in ob.data.polygons:
            poly.material_index = 0
    glb_path = os.path.join(workdir, NAME.lower() + ".glb")
    bpy.ops.export_scene.gltf(filepath=glb_path, export_format='GLB',
                              export_apply=False)
    RECORD["outputs"] = {"blend": blend_path, "glb": glb_path,
                         "glb_materials": "one ExportVC + COLOR_0 per skinned mesh"}
    with open(os.path.join(workdir, "build_record.json"), "w") as f:
        json.dump(RECORD, f, indent=1, sort_keys=True)
    print("BUILD OK", RECORD["body"], "bones", len(bones))


def posed_strain(ob, part, arm_ob):
    edges = set()
    for idxs, _ in part.faces:
        n = len(idxs)
        for a in range(n):
            i, j = idxs[a], idxs[(a + 1) % n]
            edges.add((min(i, j), max(i, j)))
    rest = {e: (part.verts[e[0]] - part.verts[e[1]]).length for e in edges}
    pose = {
        "mixamorig:Neck": (0.436, 0, 0),
        "mixamorig:Head": (0, 0, 0.30),
        "mixamorig:Spine": (0.12, 0, 0),
        "mixamorig:LeftArm": (-0.55, 0, 0),
        "mixamorig:LeftForeArm": (-0.50, 0, 0),
        "mixamorig:LeftHand": (0.40, 0, 0),
        "mixamorig:LeftUpLeg": (-0.45, 0, 0),
        "mixamorig:LeftLeg": (0.35, 0, 0),
        "mixamorig:LeftEye": (0, 0, 0.30),
        "mixamorig:RightEye": (0, 0, 0.30),
    }
    for bn, rot in pose.items():
        pb = arm_ob.pose.bones[bn]
        pb.rotation_mode = 'XYZ'
        pb.rotation_euler = rot
    dg = bpy.context.evaluated_depsgraph_get()
    ev = ob.evaluated_get(dg)
    me = ev.to_mesh()
    posed = [ev.matrix_world @ v.co for v in me.vertices]
    ev.to_mesh_clear()
    for bn in pose:
        arm_ob.pose.bones[bn].rotation_euler = (0, 0, 0)
    bpy.context.view_layer.update()
    W_L = Vector((SPEC["arm"]["wrist"][0], SPEC["arm"]["wrist"][1],
                  SPEC["arm"]["wrist"][2]))
    S_L = Vector((SPEC["arm"]["shoulder"][0] + 0.144, 0.0, 1.398))

    def zone(e):
        a, b = part.verts[e[0]], part.verts[e[1]]
        if 1.435 <= a.z <= 1.470 and 1.435 <= b.z <= 1.470:
            return "neck_weld"
        if (a - W_L).length < 0.045 and (b - W_L).length < 0.045:
            return "wrist_weld_L"
        if (a - S_L).length < 0.11 and (b - S_L).length < 0.11:
            return "shoulder_L"
        if 0.80 <= a.z <= 0.93 and 0.80 <= b.z <= 0.93 and a.x > 0.04 and b.x > 0.04:
            return "hip_L"
        return None

    out = {}
    for e, rl in rest.items():
        if rl <= 0.0:
            continue
        zn = zone(e)
        if zn is None:
            continue
        pl = (posed[e[0]] - posed[e[1]]).length
        st = abs(pl - rl) / rl
        if st > out.get(zn, 0.0):
            out[zn] = round(st, 4)
    return out


# The right hand is the mirrored left hand; build lazily at first use.
_RIGHT_HAND = [None, None, None]


def _prepare_right_hand():
    W_L = Vector((SPEC["arm"]["wrist"][0], SPEC["arm"]["wrist"][1],
                  SPEC["arm"]["wrist"][2]))
    hp, joints, wr = build_hand(1.0, W_L)
    mp = mirror_part(hp, [("Left", "Right")])
    mj = {}
    for fname, js in joints.items():
        mj[fname] = [Vector((-v.x, v.y, v.z)) for v in js]
    _RIGHT_HAND[0] = mp
    _RIGHT_HAND[1] = mj
    _RIGHT_HAND[2] = wr


_prepare_right_hand()
main()
