#!/usr/bin/env python3
"""Compares the BST import census dump against an independent
parse of the same SMD text (this script's own parser), for
each candidate Euler composition order. Reports, per order,
the max disagreement in per-frame relative rotation angle
(degrees, relative to the file's frame 0 — a basis-invariant
quantity) and in translation delta norms. The order whose
angles agree is the format's convention, determined by
measurement."""
import json
import math
import sys


def q_mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]


def q_conj(q):
    return [-q[0], -q[1], -q[2], q[3]]


def q_norm(q):
    n = math.sqrt(sum(c * c for c in q))
    return [c / n for c in q] if n else [0.0, 0.0, 0.0, 1.0]


def q_axis(axis, ang):
    s = math.sin(ang / 2)
    q = [0.0, 0.0, 0.0, math.cos(ang / 2)]
    q[axis] = s
    return q


def q_from_euler(order, angles):
    # order token ABC: R = RA * RB * RC (first-named outermost)
    axes = {"X": 0, "Y": 1, "Z": 2}
    out = [0.0, 0.0, 0.0, 1.0]
    for letter in order:
        out = q_mul(out, q_axis(axes[letter], angles[axes[letter]]))
    return out


def angle_deg(a, b):
    d = q_mul(b, q_conj(q_norm(a)))
    w = min(1.0, abs(d[3]))
    return math.degrees(2 * math.acos(w))


def parse_smd(path):
    nodes = {}
    frames = {}
    section = None
    cur = None
    for raw in open(path):
        line = raw.strip()
        if not line or line.startswith("//"):
            continue
        if line in ("nodes", "skeleton", "triangles", "vertexanimation"):
            section = line
            continue
        if line == "end":
            section = None
            continue
        if line.startswith("version"):
            continue
        if section == "nodes":
            parts = line.split('"')
            nid = int(parts[0].split()[0])
            nodes[nid] = parts[1]
        elif section == "skeleton":
            if line.startswith("time"):
                cur = int(line.split()[1])
                frames[cur] = {}
            else:
                toks = line.split()
                nid = int(toks[0])
                vals = [float(x) for x in toks[1:]]
                frames[cur][nodes[nid]] = (vals[:3], vals[3:])
    return nodes, frames


def main():
    smd_path, dump_path = sys.argv[1], sys.argv[2]
    nodes, frames = parse_smd(smd_path)
    dump = json.load(open(dump_path))
    fstart = dump["frame_start"]
    print("frame_start", fstart, "frame_end", dump["frame_end"])
    pelvis_rest = dump["rest"]["ValveBiped.Bip01_Pelvis"]["head"]
    print("BST pelvis rest head:", pelvis_rest, "(SMD rest z=39 -> scale probe)")
    forearm_len = dump["rest"]["ValveBiped.Bip01_L_Forearm"]["length"]
    print("BST L_Forearm bone length:", forearm_len, "(child offset 10.5 units)")

    times = sorted(frames)
    orders = ["XYZ", "XZY", "YXZ", "YZX", "ZXY", "ZYX"]
    for order in orders:
        max_ang = 0.0
        worst = None
        for name in nodes.values():
            q0 = q_from_euler(order, frames[times[0]][name][1])
            for t in times:
                mine = angle_deg(q0, q_from_euler(order, frames[t][name][1]))
                bst_q = dump["frames"][str(fstart + t)][name]["quat"]
                bst_q0 = dump["frames"][str(fstart + times[0])][name]["quat"]
                # dump quats are mathutils order (w,x,y,z) -> (x,y,z,w)
                bst = angle_deg(
                    [bst_q0[1], bst_q0[2], bst_q0[3], bst_q0[0]],
                    [bst_q[1], bst_q[2], bst_q[3], bst_q[0]],
                )
                if abs(mine - bst) > max_ang:
                    max_ang = abs(mine - bst)
                    worst = (name, t, mine, bst)
        print(f"order {order}: max relative-angle disagreement {max_ang:.6f} deg, worst {worst}")

    # Translation delta norms (order-independent): compare
    # ||pos_t - pos_0|| in SMD units vs BST loc delta norms
    # scaled by the measured BST-units-per-SMD-unit factor.
    scale = pelvis_rest[2] / 39.0 if abs(pelvis_rest[2]) > 1e-9 else 1.0
    print("measured BST units per SMD unit (pelvis z):", scale)
    max_d = 0.0
    worst = None
    for name in nodes.values():
        p0 = frames[times[0]][name][0]
        b0 = dump["frames"][str(fstart + times[0])][name]["loc"]
        for t in times:
            p = frames[t][name][0]
            mine = math.dist(p, p0)
            b = dump["frames"][str(fstart + t)][name]["loc"]
            bst = math.dist(b, b0) / scale if scale else 0.0
            if abs(mine - bst) > max_d:
                max_d = abs(mine - bst)
                worst = (name, t, mine, bst)
    print(f"translation delta-norm max disagreement: {max_d:.6f} units, worst {worst}")


if __name__ == "__main__":
    main()
