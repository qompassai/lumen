#!/usr/bin/env python3
"""Independent transposition measurement instrument.

Mocap Transposition Programme, Phase B (the Phase C verifier).
Pure Python stdlib. Shares NO code with the Rust retarget
core: forward kinematics, interpolation, and every metric
below are written here from the document formats alone.

Inputs
------
--clip   A frozen (or draft) torogao-motion-clip/2 JSON
         document: joint rotation (quaternion xyzw),
         joint translation, and morph channels (morphs do
         not affect FK and are ignored, by name, in the
         report).
--rig    A lumen-rig/1 document: nodes with id, parent,
         translation, and optional rotation (xyzw) / scale.
--source A source-motion re-expression JSON document:
           {
             "positions": { "<rig node id>": [[x,y,z], ...] },
             "source_space": {
               "positions": { "<source joint>": [[x,y,z], ...] },
               "chains": {
                 "<target effector id>": {
                   "source_chain": ["<root>", ..., "<effector>"],
                   "target_chain": ["<root>", ..., "<effector>"]
                 }
               }
             }
           }
         "positions" is the source motion re-expressed on
         the target skeleton (world positions per node per
         frame) and feeds metrics (a) and the source side
         of (b). "source_space" carries the source
         skeleton's own world positions and feeds (c).
         Either part may be omitted; the corresponding
         metric is then reported as not_run.

Metrics (programme RECORD section 2 tolerances are the
caller's; this instrument only measures)
------------------------------------------
(a) Joint-trajectory deviation: per-frame Euclidean
    distance between FK world positions from the clip and
    the re-expressed source positions, over nodes present
    in both. Reports mean / p95 / max in metres.
(b) Foot-skate: contact intervals are detected per foot
    (default node ids foot.L / foot.R, override with
    --feet) by BOTH thresholds, stated here as the
    instrument's constants:
      * foot height <= (the foot's minimum height over the
        clip) + CONTACT_HEIGHT_EPS_M (0.02 m), and
      * |vertical velocity| <= CONTACT_VEL_EPS_MPS
        (0.10 m/s, central differences at the clip rate).
    An interval is a maximal run of >= MIN_CONTACT_FRAMES
    (2) contact frames. For each interval the instrument
    reports the total horizontal displacement from its
    first to its last frame; the headline number is the
    mean of those totals over intervals, in millimetres.
    The mean per-frame horizontal displacement during
    contact is reported alongside. Computed for the target
    (FK over the clip) and for the source (re-expressed
    positions) alike.
(c) End-effector reach error: for each declared chain,
    the expected effector position is the target chain
    root's FK world position plus the source direction
    (source effector minus source chain root, normalised)
    scaled by the target chain length (sum of the rig's
    rest local-translation lengths along the target
    chain). The error is the distance between that
    expectation and the FK effector position; mean / max
    in metres.

Self-test
---------
--self-test builds a synthetic rig + clip whose foot moves
exactly 30 mm during one planted contact interval and
asserts the instrument measures 30 mm +/- 2 mm, plus a
zero-deviation sanity check. Exit 0 = PASS.
"""

import argparse
import json
import math
import sys

CONTACT_HEIGHT_EPS_M = 0.02
CONTACT_VEL_EPS_MPS = 0.10
MIN_CONTACT_FRAMES = 2


# ------------------------------------------------------------------
# Small vector / quaternion helpers (written for this instrument)
# ------------------------------------------------------------------

def v_add(a, b):
    return [a[0] + b[0], a[1] + b[1], a[2] + b[2]]


def v_sub(a, b):
    return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]


def v_scale(a, s):
    return [a[0] * s, a[1] * s, a[2] * s]


def v_len(a):
    return math.sqrt(a[0] * a[0] + a[1] * a[1] + a[2] * a[2])


def v_dist(a, b):
    return v_len(v_sub(a, b))


def q_norm(q):
    n = math.sqrt(sum(c * c for c in q))
    if n == 0.0:
        return [0.0, 0.0, 0.0, 1.0]
    return [c / n for c in q]


def q_mul(a, b):
    ax, ay, az, aw = a
    bx, by, bz, bw = b
    return [
        aw * bx + ax * bw + ay * bz - az * by,
        aw * by - ax * bz + ay * bw + az * bx,
        aw * bz + ax * by - ay * bx + az * bw,
        aw * bw - ax * bx - ay * by - az * bz,
    ]


def q_rotate(q, v):
    x, y, z, w = q_norm(q)
    # v + 2 * cross(q_xyz, cross(q_xyz, v) + w*v)
    cx = y * v[2] - z * v[1]
    cy = z * v[0] - x * v[2]
    cz = x * v[1] - y * v[0]
    dx = cx + w * v[0]
    dy = cy + w * v[1]
    dz = cz + w * v[2]
    ex = y * dz - z * dy
    ey = z * dx - x * dz
    ez = x * dy - y * dx
    return [v[0] + 2.0 * ex, v[1] + 2.0 * ey, v[2] + 2.0 * ez]


def q_slerp(a, b, t):
    a = q_norm(a)
    b = q_norm(b)
    dot = sum(x * y for x, y in zip(a, b))
    if dot < 0.0:
        b = [-c for c in b]
        dot = -dot
    if dot > 0.9995:
        return q_norm([a[i] + t * (b[i] - a[i]) for i in range(4)])
    theta = math.acos(max(-1.0, min(1.0, dot)))
    sin_theta = math.sin(theta)
    wa = math.sin((1.0 - t) * theta) / sin_theta
    wb = math.sin(t * theta) / sin_theta
    return [wa * a[i] + wb * b[i] for i in range(4)]


# ------------------------------------------------------------------
# Clip sampling + FK over the rig document
# ------------------------------------------------------------------

def sample_channel(keys, frame, is_quat):
    """Value of one channel at an integer frame.

    Keys are (frame, value, interp) triples; the interp of
    the key STARTING a segment governs it ('step' holds,
    anything else interpolates linearly / slerp)."""
    if frame <= keys[0][0]:
        return keys[0][1]
    if frame >= keys[-1][0]:
        return keys[-1][1]
    for i in range(len(keys) - 1):
        f0, v0, interp = keys[i]
        f1, v1, _ = keys[i + 1]
        if f0 <= frame < f1:
            if interp == "step":
                return v0
            t = (frame - f0) / (f1 - f0)
            if is_quat:
                return q_slerp(v0, v1, t)
            return [v0[k] + t * (v1[k] - v0[k]) for k in range(len(v0))]
    return keys[-1][1]


def clip_channels(clip):
    """(rotations, translations): node id -> key list."""
    rotations = {}
    translations = {}
    ignored = []
    for channel in clip.get("channels", []):
        target = channel.get("target", {})
        kind = target.get("kind")
        name = target.get("name")
        prop = target.get("property")
        keys = [
            (int(k["frame"]), k["value"], k.get("interp", "linear"))
            for k in channel.get("keys", [])
        ]
        keys.sort(key=lambda item: item[0])
        if kind == "joint" and prop == "rotation":
            rotations[name] = keys
        elif kind == "joint" and prop == "translation":
            translations[name] = keys
        else:
            ignored.append(f"{kind}:{name}:{prop}")
    return rotations, translations, ignored


def fk_positions(rig, clip):
    """World positions per node per frame: {id: [[x,y,z], ...]}.

    FK is computed from the rig document's rest locals and
    the clip's joint channels; nodes the clip does not drive
    ride their rest locals."""
    nodes = rig["nodes"]
    order = [n["id"] for n in nodes]
    by_id = {n["id"]: n for n in nodes}
    start = int(clip["range"]["start"])
    end = int(clip["range"]["end"])
    rotations, translations, _ = clip_channels(clip)
    out = {node_id: [] for node_id in order}
    for frame in range(start, end + 1):
        world_pos = {}
        world_rot = {}
        for node_id in order:
            node = by_id[node_id]
            local_t = node.get("translation", [0.0, 0.0, 0.0])
            if node_id in translations:
                local_t = sample_channel(translations[node_id], frame, False)
            local_q = node.get("rotation", [0.0, 0.0, 0.0, 1.0])
            if node_id in rotations:
                local_q = sample_channel(rotations[node_id], frame, True)
            parent = node.get("parent")
            if parent is None:
                world_pos[node_id] = [float(c) for c in local_t]
                world_rot[node_id] = q_norm([float(c) for c in local_q])
            else:
                world_pos[node_id] = v_add(
                    world_pos[parent],
                    q_rotate(world_rot[parent], [float(c) for c in local_t]),
                )
                world_rot[node_id] = q_norm(
                    q_mul(world_rot[parent], [float(c) for c in local_q])
                )
            out[node_id].append(world_pos[node_id])
    return out, start


# ------------------------------------------------------------------
# Metrics
# ------------------------------------------------------------------

def percentile(values, pct):
    if not values:
        return None
    ordered = sorted(values)
    rank = (len(ordered) - 1) * pct / 100.0
    low = int(math.floor(rank))
    high = int(math.ceil(rank))
    if low == high:
        return ordered[low]
    return ordered[low] + (ordered[high] - ordered[low]) * (rank - low)


def trajectory_deviation(fk, source_positions):
    per_joint = {}
    all_distances = []
    for node_id, source_track in source_positions.items():
        if node_id not in fk:
            continue
        distances = [
            v_dist(fk[node_id][i], source_track[i])
            for i in range(min(len(fk[node_id]), len(source_track)))
        ]
        if distances:
            per_joint[node_id] = {
                "mean_m": sum(distances) / len(distances),
                "max_m": max(distances),
                "frames": len(distances),
            }
            all_distances.extend(distances)
    if not all_distances:
        return {"status": "not_run", "reason": "no shared joints"}
    return {
        "status": "measured",
        "mean_m": sum(all_distances) / len(all_distances),
        "p95_m": percentile(all_distances, 95.0),
        "max_m": max(all_distances),
        "samples": len(all_distances),
        "per_joint": per_joint,
    }


def detect_contacts(track, rate_hz):
    """Contact frame mask for one foot track (see module docs)."""
    n = len(track)
    if n == 0:
        return []
    min_height = min(p[1] for p in track)
    mask = []
    for i in range(n):
        if i == 0:
            vel = (track[1][1] - track[0][1]) * rate_hz if n > 1 else 0.0
        elif i == n - 1:
            vel = (track[n - 1][1] - track[n - 2][1]) * rate_hz
        else:
            vel = (track[i + 1][1] - track[i - 1][1]) * rate_hz / 2.0
        mask.append(
            track[i][1] <= min_height + CONTACT_HEIGHT_EPS_M
            and abs(vel) <= CONTACT_VEL_EPS_MPS
        )
    return mask


def foot_skate(track, rate_hz):
    """Skate summary for one foot track (metres in, mm out)."""
    mask = detect_contacts(track, rate_hz)
    intervals = []
    i = 0
    while i < len(mask):
        if mask[i]:
            j = i
            while j + 1 < len(mask) and mask[j + 1]:
                j += 1
            if j - i + 1 >= MIN_CONTACT_FRAMES:
                start = track[i]
                end = track[j]
                total_mm = 1000.0 * math.hypot(
                    end[0] - start[0], end[2] - start[2]
                )
                per_frame = [
                    1000.0
                    * math.hypot(
                        track[k + 1][0] - track[k][0],
                        track[k + 1][2] - track[k][2],
                    )
                    for k in range(i, j)
                ]
                intervals.append(
                    {
                        "start_frame": i,
                        "end_frame": j,
                        "total_horizontal_mm": total_mm,
                        "mean_per_frame_mm": (
                            sum(per_frame) / len(per_frame) if per_frame else 0.0
                        ),
                    }
                )
            i = j + 1
        else:
            i += 1
    if not intervals:
        return {"status": "not_run", "reason": "no contact intervals detected"}
    totals = [iv["total_horizontal_mm"] for iv in intervals]
    per_frames = [iv["mean_per_frame_mm"] for iv in intervals]
    return {
        "status": "measured",
        "intervals": intervals,
        "mean_interval_total_mm": sum(totals) / len(totals),
        "mean_per_frame_mm": sum(per_frames) / len(per_frames),
    }


def chain_length(rig, chain):
    """Sum of rest local-translation lengths along a chain
    (root excluded: its own offset is not a segment)."""
    by_id = {n["id"]: n for n in rig["nodes"]}
    total = 0.0
    for node_id in chain[1:]:
        total += v_len(by_id[node_id].get("translation", [0.0, 0.0, 0.0]))
    return total


def reach_error(fk, rig, source_space):
    positions = source_space.get("positions", {})
    chains = source_space.get("chains", {})
    report = {}
    for effector, spec in chains.items():
        source_chain = spec["source_chain"]
        target_chain = spec["target_chain"]
        if effector not in fk or source_chain[0] not in positions:
            report[effector] = {"status": "not_run", "reason": "missing tracks"}
            continue
        target_len = chain_length(rig, target_chain)
        root_target = target_chain[0]
        errors = []
        frames = min(
            len(fk[effector]),
            len(positions[source_chain[0]]),
            len(positions[source_chain[-1]]),
        )
        # Measure cure (Owner ruling 2026-12-01, mocap RECORD
        # "Floor investigation" / "Measure cure" sections): HAND
        # effectors are measured in position form over congruent
        # chains - target wrist minus target shoulder point,
        # against lambda * (source wrist minus source clavicle
        # point), lambda = congruent chain-length ratio. The old
        # form charged |actual hand - a synthetic full-extension
        # point| over chains offset by one segment (source
        # clavicle->fingers vs target clavicle-node->wrist), which
        # priced the source clip's bend statistics, not placement.
        # Feet keep the original form unchanged.
        cured = (
            effector.endswith("Hand")
            and len(source_chain) >= 3
            and len(target_chain) >= 3
            and target_chain[1] in fk
            and source_chain[-2] in positions
        )
        if cured:
            src_wrist = source_chain[-2]
            tgt_shoulder = target_chain[1]
            tgt_len = chain_length(rig, target_chain[1:])
            src_len = 0.0
            for j in range(len(source_chain) - 2):
                src_len += v_len(
                    v_sub(
                        positions[source_chain[j + 1]][0],
                        positions[source_chain[j]][0],
                    )
                )
            lam = tgt_len / src_len if src_len > 1e-12 else 1.0
            for i in range(frames):
                tgt_vec = v_sub(fk[effector][i], fk[tgt_shoulder][i])
                src_vec = v_sub(
                    positions[src_wrist][i], positions[source_chain[0]][i]
                )
                errors.append(v_len(v_sub(tgt_vec, v_scale(src_vec, lam))))
        else:
            for i in range(frames):
                direction = v_sub(
                    positions[source_chain[-1]][i], positions[source_chain[0]][i]
                )
                length = v_len(direction)
                if length < 1e-12:
                    continue
                expected = v_add(
                    fk[root_target][i], v_scale(direction, target_len / length)
                )
                errors.append(v_dist(expected, fk[effector][i]))
        if not errors:
            report[effector] = {"status": "not_run", "reason": "no usable frames"}
        else:
            entry = {
                "status": "measured",
                "mean_m": sum(errors) / len(errors),
                "max_m": max(errors),
                "frames": len(errors),
                "target_chain_length_m": target_len,
            }
            if cured:
                entry["form"] = "position (measure cure 2026-12-01)"
                entry["congruent_target_chain_length_m"] = tgt_len
                entry["lambda"] = lam
            report[effector] = entry
    return report

# ------------------------------------------------------------------
# Driver
# ------------------------------------------------------------------

def measure(clip, rig, source, feet):
    fk, _start = fk_positions(rig, clip)
    rate = clip.get("rate", {"num": 30, "den": 1})
    rate_hz = rate["num"] / rate["den"]
    _, _, ignored = clip_channels(clip)
    report = {
        "instrument": "transposition_measure.py (stdlib, independent of the Rust core)",
        "thresholds": {
            "contact_height_eps_m": CONTACT_HEIGHT_EPS_M,
            "contact_vel_eps_mps": CONTACT_VEL_EPS_MPS,
            "min_contact_frames": MIN_CONTACT_FRAMES,
        },
        "ignored_channels": ignored,
    }
    source_positions = (source or {}).get("positions")
    if source_positions:
        report["trajectory_deviation"] = trajectory_deviation(fk, source_positions)
    else:
        report["trajectory_deviation"] = {
            "status": "not_run",
            "reason": "no source re-expression supplied",
        }
    skate = {}
    for foot in feet:
        entry = {}
        if foot in fk:
            entry["target"] = foot_skate(fk[foot], rate_hz)
        if source_positions and foot in source_positions:
            entry["source"] = foot_skate(source_positions[foot], rate_hz)
        skate[foot] = entry or {"status": "not_run", "reason": "foot not found"}
    report["foot_skate"] = skate
    source_space = (source or {}).get("source_space")
    if source_space:
        report["reach_error"] = reach_error(fk, rig, source_space)
    else:
        report["reach_error"] = {
            "status": "not_run",
            "reason": "no source_space supplied",
        }
    return report


def load_json(path):
    with open(path, "r", encoding="utf-8") as handle:
        return json.load(handle)


# ------------------------------------------------------------------
# Self-test: planted skate of exactly 30 mm
# ------------------------------------------------------------------

def self_test():
    # One-node rig: the foot is the root, so its world track
    # is exactly the clip's translation channel.
    rig = {
        "format": "lumen-rig/1",
        "name": "self-test-rig",
        "nodes": [
            {"id": "foot.L", "parent": None, "translation": [0.0, 0.01, 0.0]}
        ],
    }
    # Frames 0-5: contact (height 0.01, the clip minimum),
    # sliding +x by 7.5 mm/frame over frames 0-4 -> exactly
    # 30 mm over the interval, then settled at frame 5 (the
    # settle frame keeps the last sliding frame's central-
    # difference vertical velocity inside the contact band).
    # Frames 6-9: airborne (height 0.30), returning.
    keys = []
    for frame in range(10):
        if frame <= 5:
            value = [0.0075 * min(frame, 4), 0.01, 0.0]
        else:
            value = [0.03 - 0.0075 * (frame - 5), 0.30, 0.0]
        keys.append(
            {
                "frame": frame,
                "interp": "step" if frame == 9 else "linear",
                "value": value,
            }
        )
    clip = {
        "format": "torogao-motion-clip/2",
        "name": "self-test",
        "rate": {"num": 30, "den": 1},
        "range": {"start": 0, "end": 9},
        "channels": [
            {
                "target": {
                    "kind": "joint",
                    "name": "foot.L",
                    "property": "translation",
                },
                "keys": keys,
            }
        ],
    }
    fk, _ = fk_positions(rig, clip)
    skate = foot_skate(fk["foot.L"], 30.0)
    if skate.get("status") != "measured":
        print(f"SELF-TEST FAIL: no contact interval detected: {skate}")
        return 1
    measured = skate["mean_interval_total_mm"]
    if abs(measured - 30.0) > 2.0:
        print(f"SELF-TEST FAIL: planted 30 mm skate measured {measured:.3f} mm")
        return 1
    deviation = trajectory_deviation(fk, {"foot.L": fk["foot.L"]})
    if deviation.get("mean_m", 1.0) != 0.0:
        print(f"SELF-TEST FAIL: identical tracks deviate: {deviation}")
        return 1
    print(
        "SELF-TEST PASS: planted skate 30.000 mm measured "
        f"{measured:.3f} mm (tolerance +/-2 mm); zero-deviation sanity ok"
    )
    return 0


def main(argv):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--clip")
    parser.add_argument("--rig")
    parser.add_argument("--source")
    parser.add_argument("--feet", nargs="*", default=["foot.L", "foot.R"])
    parser.add_argument("--out")
    parser.add_argument("--self-test", action="store_true")
    args = parser.parse_args(argv)
    if args.self_test:
        return self_test()
    if not (args.clip and args.rig):
        parser.error("--clip and --rig are required unless --self-test")
    clip = load_json(args.clip)
    rig = load_json(args.rig)
    source = load_json(args.source) if args.source else None
    report = measure(clip, rig, source, args.feet)
    text = json.dumps(report, indent=1, sort_keys=True)
    if args.out:
        with open(args.out, "w", encoding="utf-8") as handle:
            handle.write(text + "\n")
    print(text)
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
