#!/usr/bin/env python3
"""measure_factory.py — the factory-route landmark instrument.

    python3 measure_factory.py <build.glb> <stature_m> [stations.json]

Reads a build_character.py GLB (merged body mesh + mixamorig
armature) and emits the 27-landmark measurement set of the
proportion-template gate, in stature fractions, plus raw metre
values where the gate needs them. One instrument reads the control
build (canonical spec) and the template-derived builds, so both
figures come from the same code (estate W-2 discipline).

Landmark definitions are the template instrument's (tools/measure.py
of the base-mesh programme), adapted to the factory artefact, which
has no part-separated kit: parts are recovered from the skin weights
(dominant bone per vertex) and the skeleton from the GLB node tree.

Frame: glTF is Y-up; positions are mapped back to the foundry frame
(metres, Z-up, front = -Y, character-left = +X) at load:
foundry = (x_g, -z_g, y_g).

Girths: the factory body is a set of discrete loft rings, so girths
are measured per ring and interpolated, never from z-bands that can
fall between rings. Torso rings (24+ segments) use the extent
ellipse (Ramanujan); limb rings (12-16 segments) use the PCA ellipse
of the ring's vertices (orientation- and polygon-count-free: for
angle-uniform ring sampling the covariance eigenvalues are a^2/2,
b^2/2). Limb girth landmarks evaluate the interpolated girth(t) at
the template instrument's band centres.
"""
import json
import math
import struct
import sys

import numpy as np


# ---------------------------------------------------------------- GLB
def read_glb(path):
    with open(path, "rb") as f:
        data = f.read()
    magic, _ver, _len = struct.unpack_from("<III", data, 0)
    if magic != 0x46546C67:
        raise ValueError("not a GLB")
    off = 12
    js, bin_chunk = None, None
    while off < len(data):
        clen, ctype = struct.unpack_from("<II", data, off)
        chunk = data[off + 8: off + 8 + clen]
        if ctype == 0x4E4F534A:
            js = json.loads(chunk)
        elif ctype == 0x004E4942:
            bin_chunk = chunk
        off += 8 + clen
    return js, bin_chunk


def accessor(js, bin_chunk, idx):
    acc = js["accessors"][idx]
    bv = js["bufferViews"][acc["bufferView"]]
    start = bv.get("byteOffset", 0) + acc.get("byteOffset", 0)
    ncomp = {"SCALAR": 1, "VEC2": 2, "VEC3": 3, "VEC4": 4}[acc["type"]]
    dtype = {5126: np.float32, 5123: np.uint16, 5125: np.uint32,
             5121: np.uint8}[acc["componentType"]]
    arr = np.frombuffer(bin_chunk, dtype=dtype,
                        count=acc["count"] * ncomp, offset=start)
    return arr.reshape(acc["count"], ncomp) if ncomp > 1 else arr


def node_world(js):
    """World matrices of every node (TRS compose up the tree)."""
    def local(node):
        m = np.eye(4)
        if "matrix" in node:
            return np.array(node["matrix"], float).reshape(4, 4).T
        t = np.array(node.get("translation", [0, 0, 0]), float)
        x, y, z, w = node.get("rotation", [0, 0, 0, 1])
        s = np.array(node.get("scale", [1, 1, 1]), float)
        rot = np.array([
            [1 - 2 * (y * y + z * z), 2 * (x * y - z * w),
             2 * (x * z + y * w)],
            [2 * (x * y + z * w), 1 - 2 * (x * x + z * z),
             2 * (y * z - x * w)],
            [2 * (x * z - y * w), 2 * (y * z + x * w),
             1 - 2 * (x * x + y * y)]])
        m[:3, :3] = rot * s
        m[:3, 3] = t
        return m

    worlds = {}

    def walk(idx, parent):
        w = parent @ local(js["nodes"][idx])
        worlds[idx] = w
        for c in js["nodes"][idx].get("children", []):
            walk(c, w)

    for scene in js["scenes"]:
        for root in scene["nodes"]:
            walk(root, np.eye(4))
    return worlds


def to_foundry(p):
    """glTF (x, up, -front) -> foundry (x, front=-Y, up=Z)."""
    p = np.asarray(p, float)
    out = np.empty_like(p)
    out[..., 0] = p[..., 0]
    out[..., 1] = -p[..., 2]
    out[..., 2] = p[..., 1]
    return out


def load_build(path):
    js, bin_chunk = read_glb(path)
    worlds = node_world(js)
    best = None
    for mi, mesh in enumerate(js["meshes"]):
        for prim in mesh["primitives"]:
            if "JOINTS_0" not in prim["attributes"]:
                continue
            pos = accessor(js, bin_chunk, prim["attributes"]["POSITION"])
            if best is None or len(pos) > best[0]:
                best = (len(pos), mi, prim)
    _, mi, prim = best
    mesh_node = next(i for i, n in enumerate(js["nodes"])
                     if n.get("mesh") == mi and "skin" in n)
    pos = accessor(js, bin_chunk, prim["attributes"]["POSITION"])
    joints = accessor(js, bin_chunk, prim["attributes"]["JOINTS_0"])
    weights = accessor(js, bin_chunk, prim["attributes"]["WEIGHTS_0"])
    wmat = worlds[mesh_node]
    pos_w = (wmat[:3, :3] @ pos.T).T + wmat[:3, 3]
    skin = js["skins"][js["nodes"][mesh_node]["skin"]]
    bone_names, bone_pos = {}, {}
    for jidx, node_idx in enumerate(skin["joints"]):
        name = js["nodes"][node_idx]["name"]
        bone_names[jidx] = name
        bone_pos[name] = to_foundry(worlds[node_idx][:3, 3])
    dom = joints[np.arange(len(pos)), np.argmax(weights, axis=1)]
    dom_names = np.array([bone_names[int(j)] for j in dom])
    return to_foundry(pos_w), dom_names, weights, joints, bone_names, \
        bone_pos


# ---------------------------------------------------------------- math
def ellipse_perimeter(a, b):
    if a <= 0 or b <= 0:
        return 0.0
    return math.pi * (3 * (a + b) - math.sqrt((3 * a + b) * (a + 3 * b)))


def ring_girth_extent(verts):
    w = verts[:, 0].max() - verts[:, 0].min()
    d = verts[:, 1].max() - verts[:, 1].min()
    return ellipse_perimeter(w / 2, d / 2)


def ring_girth_pca(verts2):
    """verts2: ring vertices projected onto two axes spanning the
    ring plane. a, b from the covariance eigenvalues."""
    c = verts2 - verts2.mean(axis=0)
    cov = (c.T @ c) / max(len(verts2), 1)
    ev = np.linalg.eigvalsh(cov)
    b = math.sqrt(2 * max(ev[0], 0.0))
    a = math.sqrt(2 * max(ev[1], 0.0))
    return ellipse_perimeter(a, b)


def interp_at(samples, x):
    """samples: sorted [(key, value)]; linear interp, clamped."""
    if x <= samples[0][0]:
        return samples[0][1]
    if x >= samples[-1][0]:
        return samples[-1][1]
    for i in range(len(samples) - 1):
        (x0, v0), (x1, v1) = samples[i], samples[i + 1]
        if x0 <= x <= x1:
            t = 0.0 if x1 == x0 else (x - x0) / (x1 - x0)
            return v0 + t * (v1 - v0)
    return samples[-1][1]


def search_extremum(samples, zc, window, mode):
    """Extremum of the interpolated girth profile in the window,
    with the station refined by a parabola through the three ring
    samples around the extremum — the factory loft's rows are a
    coarse canonical grid, and the profile's true extremum (which
    the converter's z-warp places on the station) generally falls
    between rows."""
    cand = [s for s in samples if abs(s[0] - zc) <= window]
    if not cand:
        cand = samples
    pick = (max if mode == "max" else min)(cand, key=lambda s: s[1])
    i = samples.index(pick)
    z2, g2 = pick
    if 0 < i < len(samples) - 1:
        (z1, g1), (z3, g3) = samples[i - 1], samples[i + 1]
        denom = g1 - 2 * g2 + g3
        if (mode == "min" and denom > 0) or \
                (mode == "max" and denom < 0):
            dz = 0.5 * (g1 - g3) / denom
            if abs(dz) <= 1.0:
                z2 = z2 + dz * (z3 - z1) / 2
    return z2, interp_at(samples, z2)


def limb_girth_samples(verts, A, B):
    """Ring girths along segment A->B: [(t, girth)] sorted by t.
    Rings are recovered by gap-clustering the verts' axis parameter
    (a ring's verts share t up to the ring's tilt against the axis;
    inter-ring gaps are an order larger)."""
    A, B = np.asarray(A, float), np.asarray(B, float)
    d = B - A
    L = np.linalg.norm(d)
    d = d / L
    tmp = np.array([0.0, 0.0, 1.0]) if abs(d[2]) < 0.9 \
        else np.array([1.0, 0.0, 0.0])
    u = np.cross(d, tmp)
    u /= np.linalg.norm(u)
    w = np.cross(d, u)
    rel = verts - A
    t = rel @ d / L
    proj = np.stack([rel @ u, rel @ w], axis=1)
    order = np.argsort(t)
    t_s, p_s = t[order], proj[order]
    out = []
    start = 0
    for i in range(1, len(t_s) + 1):
        if i == len(t_s) or t_s[i] - t_s[i - 1] > 0.03:
            sel = p_s[start:i]
            if len(sel) >= 6:
                out.append((float(t_s[start:i].mean()),
                            ring_girth_pca(sel)))
            start = i
    out.sort()
    return out


def band_max(samples, t0, t1):
    """The template instrument's limb-girth definition: the extent
    girth over the band — for the ring-discrete factory loft, the
    widest interpolated ring girth in the band."""
    return max(interp_at(samples, t)
               for t in np.linspace(t0, t1, 26))


TORSO_BONES = {"mixamorig:Hips", "mixamorig:Spine", "mixamorig:Spine1",
               "mixamorig:Spine2", "mixamorig:Neck"}


def measure(glb_path, stature, stations):
    pos, dom, weights, joints, bone_names, bone = load_build(glb_path)
    H = stature
    M = {}

    def B(name):
        return np.asarray(bone[name], float)

    def sel(names, left_only=False):
        m = np.isin(dom, list(names))
        if left_only:
            m = m & (pos[:, 0] > 0)
        return pos[m]

    # ---- head / neck --------------------------------------------------
    hj = next(i for i, n in bone_names.items() if n == "mixamorig:Head")
    hw = np.zeros(len(pos))
    cols = np.where(joints == hj)
    hw[cols[0]] = weights[cols]
    head_v = pos[hw >= 0.02]
    M["head_height"] = (head_v[:, 2].max() - head_v[:, 2].min()) / H

    # ---- torso rings ---------------------------------------------------
    torso_v = sel(TORSO_BONES)
    zkeys = np.round(torso_v[:, 2], 4)
    rings = []
    for k in np.unique(zkeys):
        sel_r = torso_v[zkeys == k]
        if len(sel_r) >= 8:
            g = ring_girth_extent(sel_r)
            if g > 0:
                rings.append((float(k), g))
    rings.sort()
    # the neck landmark: the factory neck column is the torso-top
    # ring (neck_band radii), welded to the head loft's bottom ring
    # at the junction z (canonical 1.452). The merged junction
    # cluster mixes both rings (different centres), so read the
    # torso ring from the two extents that are purely its own: the
    # cluster's x-extent (the torso ring is the widest in x) and
    # its back depth from the weld pole — the degenerate cluster in
    # the zone, a single point at the torso ring's centre. The read
    # height is the template's neck station, capped at the junction
    # (a station above it — the male's — is inside the head loft).
    junction_z = H * (1.452 / 1.68)
    neck_z = min(stations["neck"] * H, junction_z)
    pole_y, junction = None, None
    for k in np.unique(zkeys):
        if abs(k - neck_z) > 0.02:
            continue
        sel_r = torso_v[zkeys == k]
        if len(sel_r) < 4:
            continue
        if ring_girth_extent(sel_r) == 0.0:
            pole_y = float(sel_r[:, 1].mean())
        elif junction is None or abs(k - neck_z) < junction[0]:
            junction = (abs(k - neck_z), sel_r)
    ring = junction[1]
    if pole_y is None:
        pole_y = float(ring[ring[:, 1].argmax(), 1]
                       - ring[:, 0].max())
    rx_m = float(np.abs(ring[:, 0]).max())
    ry_m = float(ring[:, 1].max() - pole_y)
    M["neck_girth"] = ellipse_perimeter(rx_m, ry_m) / H
    bz, bg = search_extremum(rings, stations["bust"] * H, 0.035 * H,
                             "max")
    M["bust_y"], M["bust_girth"] = bz / H, bg / H
    wz, wg = search_extremum(rings, stations["waist"] * H, 0.045 * H,
                             "min")
    M["waist_y"], M["waist_girth"] = wz / H, wg / H
    hz, hg = search_extremum(rings, stations["hip"] * H, 0.045 * H,
                             "max")
    M["hip_y"], M["hip_girth"] = hz / H, hg / H
    # crotch: the pelvis bottom surface on the centreline. A
    # weight-based read is weld-sensitive (the pelvis-leg weld
    # reassigns bottom-row dominance with pelvis width), so read it
    # geometrically: the lowest z-cluster of centreline verts in
    # the pelvis-bottom window — the pelvis bottom row in both the
    # control and the candidates.
    zone = pos[(np.abs(pos[:, 0]) < 0.04)
               & (pos[:, 2] > 0.46 * H) & (pos[:, 2] < 0.50 * H)]
    zk = np.round(zone[:, 2], 3)
    clusters = [(float(k), int((zk == k).sum()))
                for k in np.unique(zk)]
    clusters = [c for c in clusters if c[1] >= 6]
    M["crotch_y"] = min(c[0] for c in clusters) / H

    # ---- skeleton pivots ------------------------------------------------
    M["hip_height"] = B("mixamorig:LeftUpLeg")[2] / H
    M["knee_height"] = B("mixamorig:LeftLeg")[2] / H
    M["ankle_height"] = B("mixamorig:LeftFoot")[2] / H
    M["thigh_len"] = np.linalg.norm(
        B("mixamorig:LeftLeg") - B("mixamorig:LeftUpLeg")) / H
    M["shank_len"] = np.linalg.norm(
        B("mixamorig:LeftFoot") - B("mixamorig:LeftLeg")) / H
    # breadths are joint breadths (bone-head distance): the quantity
    # the converter transfers. The template ratios' shoulder_breadth
    # is a deltoid part-centroid distance — a different operational
    # definition, named in the spec's proportion_projection.
    SL, SR = B("mixamorig:LeftShoulder"), B("mixamorig:RightShoulder")
    M["shoulder_height"] = (SL[2] + SR[2]) / 2 / H
    M["shoulder_breadth"] = abs(SL[0] - SR[0]) / H
    M["hip_breadth"] = 2 * abs(B("mixamorig:LeftUpLeg")[0]) / H

    # ---- arms -----------------------------------------------------------
    S, E, W = SL, B("mixamorig:LeftForeArm"), B("mixamorig:LeftHand")
    M["upper_arm_len"] = np.linalg.norm(E - S) / H
    M["forearm_len"] = np.linalg.norm(W - E) / H
    arm_v = sel({"mixamorig:LeftShoulder", "mixamorig:LeftArm",
                 "mixamorig:LeftForeArm", "mixamorig:LeftHand"})
    ua = limb_girth_samples(arm_v, S, E)
    fa = limb_girth_samples(arm_v, E, W)
    M["upper_arm_girth"] = band_max(ua, 0.35, 0.65) / H
    M["forearm_girth"] = band_max(fa, 0.35, 0.65) / H
    fing = [n for n in bone_names.values()
            if "LeftHand" in n and n != "mixamorig:LeftHand"]
    fing_v = sel(set(fing))
    M["hand_len"] = np.linalg.norm(fing_v - W, axis=1).max() / H

    # ---- legs -------------------------------------------------------------
    # The factory leg loft's rings are z-stations, and the two
    # skeletons' segment parameters do not correspond (the template
    # hip/knee sit at different heights than the canonical bones),
    # so leg girths are sampled by z and evaluated in z-fraction
    # bands mapped from the template's segment bands through the
    # template's own joint heights — the correspondence both bodies
    # share.
    def z_girth_samples(verts):
        order = np.argsort(verts[:, 2])
        v_s = verts[order]
        out = []
        start = 0
        for i in range(1, len(v_s) + 1):
            if i == len(v_s) or v_s[i, 2] - v_s[i - 1, 2] > 0.01:
                sel_r = v_s[start:i]
                if len(sel_r) >= 12:
                    out.append((float(sel_r[:, 2].mean()),
                                ring_girth_pca(sel_r[:, :2])))
                start = i
        out.sort()
        return out

    # the leg is one loft; take all its verts for both segments so
    # blend-zone rings are not sampled as partial arcs
    thigh_v = sel({"mixamorig:LeftUpLeg", "mixamorig:LeftLeg"},
                  left_only=True)
    shank_v = sel({"mixamorig:LeftLeg", "mixamorig:LeftFoot"},
                  left_only=True)
    th = z_girth_samples(thigh_v)
    sh = z_girth_samples(shank_v)
    hj, kj, aj = (stations["hip_j"], stations["knee_j"],
                  stations["ankle_j"])
    d1, d2 = hj - kj, kj - aj
    M["thigh_girth"] = band_max(
        th, H * (hj - 0.6 * d1), H * (hj - 0.35 * d1)) / H
    M["calf_girth"] = band_max(
        sh, H * (kj - 0.6 * d2), H * (kj - 0.1 * d2)) / H
    M["ankle_girth"] = band_max(
        sh, H * (kj - 1.0 * d2), H * (kj - 0.85 * d2)) / H
    foot_v = sel({"mixamorig:LeftFoot", "mixamorig:LeftToeBase"})
    M["foot_len_m"] = float(foot_v[:, 1].max() - foot_v[:, 1].min())
    M["foot_len"] = M["foot_len_m"] / H
    M["foot_height"] = (foot_v[:, 2].max() - foot_v[:, 2].min()) / H
    M["stature_measured_m"] = float(pos[:, 2].max() - pos[:, 2].min())
    return M


def main(argv):
    if len(argv) not in (3, 4):
        print(__doc__)
        return 2
    stations = {"bust": 0.7624, "waist": 0.6476, "hip": 0.5440,
                "neck": 0.8617, "hip_j": 0.5786, "knee_j": 0.3127,
                "ankle_j": 0.0754}
    if len(argv) == 4:
        stations = json.load(open(argv[3]))
    m = measure(argv[1], float(argv[2]), stations)
    print(json.dumps(m, indent=1, sort_keys=True))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
