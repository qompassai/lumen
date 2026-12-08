#!/usr/bin/env python3
"""G-CANON harness (BUILD-PLAN tranche 2): the host canon1 against the
publisher's vendored canonical.py, over the 25 reference GLBs.

For each shipped pred.glb: the evaluated world bbox is computed from the
POSITION accessors' min/max, transformed by each node's world matrix
(scene graph walked from the scene roots). The vendored canonical.py
computes (center, scale) and the composed matrix; the host probe
computes the same from the same bounds; the matrices must be
bitwise-equal as f64.

Usage: run_gcanon.py <space-clone> <probe>
"""

import importlib.util
import json
import struct
import subprocess
import sys
from pathlib import Path


def load_canonical(space):
    path = Path(space) / "cas_demo" / "blender" / "codeany" / "render" / "canonical.py"
    spec = importlib.util.spec_from_file_location("cas_canonical", path)
    mod = importlib.util.module_from_spec(spec)
    sys.modules["cas_canonical"] = mod
    spec.loader.exec_module(mod)
    return mod


def mat_mul(a, b):
    return [[sum(a[i][k] * b[k][j] for k in range(4)) for j in range(4)] for i in range(4)]


def node_local_matrix(node):
    if "matrix" in node:
        m = node["matrix"]  # column-major in glTF
        return [[m[0], m[4], m[8], m[12]], [m[1], m[5], m[9], m[13]],
                [m[2], m[6], m[10], m[14]], [m[3], m[7], m[11], m[15]]]
    t = node.get("translation", [0, 0, 0])
    r = node.get("rotation", [0, 0, 0, 1])
    s = node.get("scale", [1, 1, 1])
    x, y, z, w = r
    rot = [
        [1 - 2 * (y * y + z * z), 2 * (x * y - z * w), 2 * (x * z + y * w)],
        [2 * (x * y + z * w), 1 - 2 * (x * x + z * z), 2 * (y * z - x * w)],
        [2 * (x * z - y * w), 2 * (y * z + x * w), 1 - 2 * (x * x + y * y)],
    ]
    return [
        [rot[0][0] * s[0], rot[0][1] * s[1], rot[0][2] * s[2], t[0]],
        [rot[1][0] * s[0], rot[1][1] * s[1], rot[1][2] * s[2], t[1]],
        [rot[2][0] * s[0], rot[2][1] * s[1], rot[2][2] * s[2], t[2]],
        [0, 0, 0, 1],
    ]


def world_bbox(glb_path):
    data = Path(glb_path).read_bytes()
    assert data[:4] == b"glTF"
    json_len = struct.unpack("<I", data[12:16])[0]
    doc = json.loads(data[20:20 + json_len])
    accessors = doc.get("accessors", [])
    nodes = doc.get("nodes", [])
    meshes = doc.get("meshes", [])
    lo = [float("inf")] * 3
    hi = [float("-inf")] * 3

    def apply(m, p):
        return [m[i][0] * p[0] + m[i][1] * p[1] + m[i][2] * p[2] + m[i][3] for i in range(3)]

    def visit(idx, parent_m):
        node = nodes[idx]
        m = mat_mul(parent_m, node_local_matrix(node))
        if "mesh" in node:
            for prim in meshes[node["mesh"]]["primitives"]:
                acc = accessors[prim["attributes"]["POSITION"]]
                mn, mx = acc["min"], acc["max"]
                for cx in (mn[0], mx[0]):
                    for cy in (mn[1], mx[1]):
                        for cz in (mn[2], mx[2]):
                            p = apply(m, [cx, cy, cz])
                            for i in range(3):
                                lo[i] = min(lo[i], p[i])
                                hi[i] = max(hi[i], p[i])
        for child in node.get("children", []):
            visit(child, m)

    ident = [[1 if i == j else 0 for j in range(4)] for i in range(4)]
    scene = doc["scenes"][doc.get("scene", 0)]
    for root in scene["nodes"]:
        visit(root, ident)
    return lo, hi


def bits(x):
    # The probe reports each element as the 16-digit hex of its IEEE-754
    # bit pattern (the u64 itself); format the same integer to compare.
    return f"{struct.unpack('<Q', struct.pack('<d', x))[0]:016x}"



def main():
    space, probe = sys.argv[1:3]
    canon = load_canonical(space)
    problems = []
    n = 0
    for d in sorted((Path(space) / "examples").iterdir()):
        glb = d / "pred.glb"
        if not glb.exists():
            continue
        n += 1
        lo, hi = world_bbox(glb)
        center, scale = canon.norm_from_bounds(lo, hi)
        want = canon.compose_norm_matrix(center, scale)
        out = subprocess.run(
            [probe, "canon", "--min", ",".join(repr(v) for v in lo),
             "--max", ",".join(repr(v) for v in hi)],
            capture_output=True, text=True, timeout=60)
        got = json.loads(out.stdout)
        want_bits = [bits(v) for row in want for v in row]
        if got["matrix_bits"] != want_bits:
            problems.append((d.name, "matrix bits differ",
                             {"want": want_bits, "got": got["matrix_bits"],
                              "bbox": (lo, hi)}))
        if got["center"] != list(center) or got["scale"] != scale:
            problems.append((d.name, "center/scale differ"))
    print(f"reference GLBs compared: {n}; problems: {len(problems)}")
    for p in problems:
        print("  PROBLEM", p)
    print("RUN PASS" if not problems else "RUN INVALID")
    return 0 if not problems else 1


if __name__ == "__main__":
    sys.exit(main())
