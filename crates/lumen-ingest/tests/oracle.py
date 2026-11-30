#!/usr/bin/env python3
"""Independent census oracle for the Phase 2 ingest gates.

Written from the Acclaim ASF/AMC and Biovision BVH format
descriptions, independently of the Rust readers. Pure stdlib.
Computes, for a named ASF/AMC pair or BVH file: frame count,
root displacement / path length, per-joint max local rotation
angle from rest (degrees), and FK world positions of named
joints at the first and last frame. Also converts one AMC
trial to a BVH fixture (self-verifying: every decomposed
Euler triple is recomposed and checked against the matrix).
"""
import json, math, sys

# ---------- small matrix helpers (row-major 3x3, column vectors) ----------
def mmul(A, B):
    return [[sum(A[r][k] * B[k][c] for k in range(3)) for c in range(3)] for r in range(3)]

def mvec(A, v):
    return [sum(A[r][k] * v[k] for k in range(3)) for r in range(3)]

def minv(A):  # rotation inverse = transpose
    return [[A[c][r] for c in range(3)] for r in range(3)]

def rot(axis, deg):
    t = math.radians(deg)
    c, s = math.cos(t), math.sin(t)
    if axis == 0:
        return [[1, 0, 0], [0, c, -s], [0, s, c]]
    if axis == 1:
        return [[c, 0, s], [0, 1, 0], [-s, 0, c]]
    return [[c, -s, 0], [s, c, 0], [0, 0, 1]]

AX = {"X": 0, "Y": 1, "Z": 2}

def euler(order, angles_by_axis):
    """R = R_first * R_mid * R_last for order token like 'XYZ'
    (first-named outermost), angles indexed by axis 0/1/2."""
    M = [[1, 0, 0], [0, 1, 0], [0, 0, 1]]
    for ch in order:
        a = AX[ch]
        M = mmul(M, rot(a, angles_by_axis[a]))
    return M

def angle_deg(M):
    tr = M[0][0] + M[1][1] + M[2][2]
    c = max(-1.0, min(1.0, (tr - 1.0) / 2.0))
    return math.degrees(math.acos(c))

# ---------- ASF ----------
def parse_asf(path):
    skel = {"bones": {}, "order": [], "hierarchy": {}, "length_scale": 1.0,
            "root_order": [], "root_axis": "XYZ", "root_position": [0, 0, 0],
            "root_orientation": [0, 0, 0]}
    section = None
    bone = None
    in_hier = False
    for raw in open(path):
        line = raw.strip()
        if not line or line.startswith("#"):
            continue
        if line.startswith(":"):
            section = line[1:].strip()
            continue
        f = line.split()
        if section == "units" and f[0] == "length":
            skel["length_scale"] = float(f[1])
        elif section == "root":
            if f[0] == "order":
                skel["root_order"] = f[1:]
            elif f[0] == "axis":
                skel["root_axis"] = f[1]
            elif f[0] == "position":
                skel["root_position"] = [float(x) for x in f[1:4]]
            elif f[0] == "orientation":
                skel["root_orientation"] = [float(x) for x in f[1:4]]
        elif section == "bonedata":
            if line == "begin":
                bone = {"dof": [], "limits": [], "axis": [0, 0, 0], "axis_order": "XYZ"}
            elif line == "end":
                skel["bones"][bone["name"]] = bone
                skel["order"].append(bone["name"])
                bone = None
            elif bone is not None:
                if f[0] == "name":
                    bone["name"] = f[1]
                elif f[0] == "direction":
                    bone["direction"] = [float(x) for x in f[1:4]]
                elif f[0] == "length":
                    bone["length"] = float(f[1])
                elif f[0] == "axis":
                    bone["axis"] = [float(x) for x in f[1:4]]
                    bone["axis_order"] = f[4]
                elif f[0] == "dof":
                    bone["dof"] = f[1:]
                elif "(" in line:
                    nums = line.replace("(", " ").replace(")", " ").split()
                    nums = [float(x) for x in nums if x not in ("limits",)]
                    for i in range(0, len(nums) - 1, 2):
                        bone["limits"].append((nums[i], nums[i + 1]))
        elif section == "hierarchy":
            if line == "begin":
                in_hier = True
            elif line == "end":
                in_hier = False
            elif in_hier:
                skel["hierarchy"][f[0]] = f[1:]
    # parents
    skel["parent"] = {}
    for p, children in skel["hierarchy"].items():
        for c in children:
            skel["parent"][c] = None if p == "root" else p
    return skel

def bone_local_matrix(skel, name, values):
    b = skel["bones"][name]
    angles = [0.0, 0.0, 0.0]
    for tok, v in zip(b["dof"], values):
        if tok in ("rx", "ry", "rz"):
            angles["xyz".index(tok[1])] = v
    M = euler(b["axis_order"], angles)
    C = euler(b["axis_order"], b["axis"])
    return mmul(mmul(minv(C), M), C)

def root_matrix(skel, values):
    trans = [0.0, 0.0, 0.0]
    angles = [0.0, 0.0, 0.0]
    for tok, v in zip(skel["root_order"], values):
        if tok in ("RX", "RY", "RZ"):
            angles["XYZ".index(tok[1])] = v
        else:
            trans["XYZ".index(tok[1])] = v
    return trans, euler(skel["root_axis"], angles)

def parse_amc(path):
    frames = []  # list of dict name -> values
    cur = None
    for raw in open(path):
        line = raw.strip()
        if not line or line.startswith("#") or line.startswith(":"):
            continue
        f = line.split()
        if len(f) == 1:
            try:
                int(f[0])
                cur = {}
                frames.append(cur)
                continue
            except ValueError:
                pass
        cur[f[0]] = [float(x) for x in f[1:]]
    return frames

def fk_asf(skel, frame):
    """World positions (ASF units) of every joint origin."""
    unit = 0.0254 / skel["length_scale"]
    trans, R = root_matrix(skel, frame["root"])
    pos = {"root": trans}
    rotw = {"root": R}
    # BFS over hierarchy
    queue = ["root"]
    while queue:
        p = queue.pop(0)
        for c in skel["hierarchy"].get(p, []):
            b = skel["bones"][c]
            off = [b["direction"][i] * b["length"] for i in range(3)]
            pw = mvec(rotw[p], off)
            pos[c] = [pos[p][i] + pw[i] for i in range(3)]
            vals = frame.get(c)
            local = bone_local_matrix(skel, c, vals) if vals is not None else [[1, 0, 0], [0, 1, 0], [0, 0, 1]]
            rotw[c] = mmul(rotw[p], local)
            queue.append(c)
    return pos, unit

def census_asfamc(asf_path, amc_path, probe=("head", "lhand", "rhand", "ltoes", "rtoes")):
    skel = parse_asf(asf_path)
    frames = parse_amc(amc_path)
    unit = 0.0254 / skel["length_scale"]
    maxang = {}
    for fr in frames:
        for name, vals in fr.items():
            if name == "root":
                _, M = root_matrix(skel, vals)
            else:
                M = bone_local_matrix(skel, name, vals)
            a = angle_deg(M)
            if a > maxang.get(name, 0.0):
                maxang[name] = a
    roots = []
    for fr in frames:
        t, _ = root_matrix(skel, fr["root"])
        roots.append([x * unit for x in t])
    disp = math.dist(roots[0], roots[-1])
    path = sum(math.dist(roots[i], roots[i + 1]) for i in range(len(roots) - 1))
    out = {"frames": len(frames), "bones": len(skel["bones"]),
           "limits_rows": sum(len(b["limits"]) for b in skel["bones"].values()),
           "unit_meters": unit,
           "root_displacement_m": disp, "root_path_m": path,
           "root_first_m": roots[0], "root_last_m": roots[-1],
           "max_angle_deg": {k: round(v, 4) for k, v in sorted(maxang.items())}}
    for label, fr in (("first", frames[0]), ("last", frames[-1])):
        pos, _ = fk_asf(skel, fr)
        out[f"fk_{label}"] = {p: [round(x * unit, 5) for x in pos[p]] for p in probe}
    return out

# ---------- BVH ----------
def parse_bvh(path):
    toks = open(path).read().replace("{", " { ").replace("}", " } ").split()
    it = iter(range(len(toks)))
    pos = [0]
    def nxt():
        t = toks[pos[0]]; pos[0] += 1; return t
    def parse_joint(parent):
        kw = nxt()
        assert kw in ("ROOT", "JOINT"), kw
        name = nxt()
        j = {"name": name, "parent": parent, "offset": [0, 0, 0], "channels": []}
        joints.append(j)
        assert nxt() == "{"
        while True:
            t = nxt()
            if t == "OFFSET":
                j["offset"] = [float(nxt()) for _ in range(3)]
            elif t == "CHANNELS":
                n = int(nxt())
                j["channels"] = [nxt() for _ in range(n)]
            elif t == "JOINT":
                pos[0] -= 1
                parse_joint(name)
            elif t == "End":
                assert nxt() == "Site" and nxt() == "{" and nxt() == "OFFSET"
                off = [float(nxt()) for _ in range(3)]
                assert nxt() == "}"
                joints.append({"name": name + " End Site", "parent": name,
                               "offset": off, "channels": [], "end": True})
            elif t == "}":
                return
            else:
                raise ValueError(t)
    joints = []
    assert nxt() == "HIERARCHY"
    parse_joint(None)
    assert nxt() == "MOTION"
    assert nxt() == "Frames:"
    frames_n = int(nxt())
    assert nxt() == "Frame" and nxt() == "Time:"
    frame_time = float(nxt())
    width = sum(len(j["channels"]) for j in joints)
    vals = [float(x) for x in toks[pos[0]:]]
    assert len(vals) == frames_n * width, (len(vals), frames_n * width)
    return joints, frames_n, frame_time, width, vals

def bvh_local(j, row):
    trans = [0.0, 0.0, 0.0]
    angles = [0.0, 0.0, 0.0]
    order = ""
    for ch, v in zip(j["channels"], row):
        ax = "XYZ".index(ch[0])
        if ch.endswith("position"):
            trans[ax] = v
        else:
            angles[ax] = v
            order += ch[0]
    M = euler(order, angles) if order else [[1, 0, 0], [0, 1, 0], [0, 0, 1]]
    return trans, M

def census_bvh(path, probe=()):
    joints, n, ft, width, vals = parse_bvh(path)
    starts = {}
    s = 0
    for j in joints:
        starts[j["name"]] = s
        s += len(j["channels"])
    maxang = {}
    rootpos = []
    fk = {}
    for f in range(n):
        pos = {}
        rotw = {}
        for j in joints:
            st = starts[j["name"]]
            row = vals[f * width + st: f * width + st + len(j["channels"])]
            trans, M = bvh_local(j, row)
            a = angle_deg(M)
            if a > maxang.get(j["name"], 0.0):
                maxang[j["name"]] = a
            p = j["parent"]
            if p is None:
                pos[j["name"]] = trans
                rotw[j["name"]] = M
                rootpos.append(trans)
            else:
                pw = mvec(rotw[p], j["offset"])
                base = trans if j["channels"] and j["channels"][0].endswith("position") else [0, 0, 0]
                pos[j["name"]] = [pos[p][i] + pw[i] + base[i] for i in range(3)]
                rotw[j["name"]] = mmul(rotw[p], M)
        if f in (0, n - 1):
            fk[f] = {p: pos[p] for p in probe if p in pos}
    return {"frames": n, "frame_time": ft, "joints": len(joints),
            "root_first": rootpos[0], "root_last": rootpos[-1],
            "root_displacement": math.dist(rootpos[0], rootpos[-1]),
            "max_angle_deg": {k: round(v, 4) for k, v in sorted(maxang.items())},
            "fk": {str(k): v for k, v in fk.items()}}

# ---------- AMC -> BVH converter (fixture generation, self-verifying) ----------
def euler_xyz_extract(M):
    y = math.asin(max(-1.0, min(1.0, M[0][2])))
    x = math.atan2(-M[1][2], M[2][2])
    z = math.atan2(-M[0][1], M[0][0])
    return [math.degrees(x), math.degrees(y), math.degrees(z)]

def convert(asf_path, amc_path, out_path):
    skel = parse_asf(asf_path)
    frames = parse_amc(amc_path)
    to_in = 0.0254 / skel["length_scale"] / 0.0254  # ASF units -> inches
    children = skel["hierarchy"]
    lines = ["HIERARCHY"]
    def emit(name, depth):
        pad = "\t" * depth
        if name == "root":
            lines.append("ROOT root")
        else:
            lines.append(pad + "JOINT " + name)
        lines.append(pad + "{")
        if name == "root":
            off = skel["root_position"]
        else:
            b = skel["bones"][name]
            off = [b["direction"][i] * b["length"] for i in range(3)]
        lines.append(pad + "\tOFFSET " + " ".join(f"{x * to_in:.6f}" for x in off))
        if name == "root":
            lines.append(pad + "\tCHANNELS 6 Xposition Yposition Zposition Xrotation Yrotation Zrotation")
        else:
            lines.append(pad + "\tCHANNELS 3 Xrotation Yrotation Zrotation")
        kids = children.get(name, [])
        for c in kids:
            emit(c, depth + 1)
        if not kids and name != "root":
            b = skel["bones"][name]
            end = [b["direction"][i] * b["length"] for i in range(3)]
            lines.append(pad + "\tEnd Site")
            lines.append(pad + "\t{")
            lines.append(pad + "\t\tOFFSET " + " ".join(f"{x * to_in:.6f}" for x in end))
            lines.append(pad + "\t}")
        lines.append(pad + "}")
    emit("root", 0)
    lines.append("MOTION")
    lines.append(f"Frames: {len(frames)}")
    lines.append("Frame Time: 0.0083333")
    order = []
    def collect(name):
        order.append(name)
        for c in children.get(name, []):
            collect(c)
    collect("root")
    for fr in frames:
        row = []
        for name in order:
            if name == "root":
                trans, M = root_matrix(skel, fr["root"])
                row += [f"{x * to_in:.6f}" for x in trans]
                row += [f"{a:.6f}" for a in euler_xyz_extract(M)]
            else:
                vals = fr.get(name)
                M = bone_local_matrix(skel, name, vals) if vals is not None else [[1, 0, 0], [0, 1, 0], [0, 0, 1]]
                e = euler_xyz_extract(M)
                # self-verify the decomposition
                R = euler("XYZ", e)
                err = max(abs(R[r][c] - M[r][c]) for r in range(3) for c in range(3))
                assert err < 1e-6, (name, err)
                row += [f"{a:.6f}" for a in e]
        lines.append(" ".join(row))
    open(out_path, "w").write("\n".join(lines) + "\n")
    return {"converted": out_path, "frames": len(frames), "joints": len(order)}

if __name__ == "__main__":
    cmd = sys.argv[1]
    if cmd == "asfamc":
        print(json.dumps(census_asfamc(sys.argv[2], sys.argv[3]), indent=1))
    elif cmd == "bvh":
        probe = sys.argv[3].split(",") if len(sys.argv) > 3 and sys.argv[3] else ()
        print(json.dumps(census_bvh(sys.argv[2], probe), indent=1))
    elif cmd == "convert":
        print(json.dumps(convert(sys.argv[2], sys.argv[3], sys.argv[4]), indent=1))
