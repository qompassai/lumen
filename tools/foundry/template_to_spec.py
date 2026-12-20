#!/usr/bin/env python3
"""template_to_spec.py — the proportion-template -> foundry-spec converter.

    python3 template_to_spec.py <template.json> <delta.json> <out_spec.json>

Consumes a `proportion-template/1` spec (stature-normalized proportion
system, measured from the Stylised Base Mesh oracle pair) plus a
`foundry-delta/1` character delta (stature, hair, palette/garment
overrides) and emits a foundry spec for build_character.py (the D-654
builder, hash of record b50faeb2...).

The foundry frame is canonical: the builder's skeleton (bone_table),
weight bands, face sculpt and hair are constants of a 1.68 m frame,
scaled only by (radial_scale, z_scale). The converter therefore derives
exactly the spec-addressable surfaces from the template:

  * torso/pelvis/head section radii, resampled at the canonical
    z stations in stature-fraction space (the template's measured
    shape is preserved; the canonical skeleton heights are not the
    template's to move);
  * leg section radii from the template thigh/shank station profiles
    (hip->knee, knee->ankle), at the canonical leg z stations;
  * the arm chain (shoulder/elbow/wrist) and arm radii from the
    template arm joints and station profiles (girth-equivalent
    circle radii: the factory arm is a circular tube);
  * the hand from the template hand, per finger, with phalange
    lengths solved so the curled fingertip lands on the template's
    tip_dist invariant (the hand spec is NOT scaled by the builder,
    so hand values are emitted in metres at the target stature);
  * bust placement/amp from the template bust station and measured
    breast projection depth.

Everything the factory fixes is emitted at its canonical value and
the difference from the template is recorded, per landmark, in the
spec's `proportion_projection` block — no proportion information is
silently lost. The output is a pure function of the two inputs
(byte-identical across runs and across the lumen/torogao trees).
"""
import json
import math
import sys

CANON_H = 1.68  # the foundry canonical frame height, metres

# Canonical grids of record (from reference/prima_spec.json, the
# batch-1 canonical spec): the stations the factory skeleton is built
# around. Radii at these stations are what the template supplies.
TORSO_Z = [1.452, 1.44, 1.415, 1.375, 1.33, 1.28, 1.235, 1.185, 1.135,
           1.08, 0.99, 0.94]
PELVIS_Z = [0.97, 0.94, 0.91, 0.875, 0.845, 0.815, 0.782]
HEAD_ZN = [(1.452, 24), (1.462, 32), (1.478, 32), (1.50, 32),
           (1.53, 32), (1.56, 32), (1.585, 32), (1.605, 32),
           (1.625, 32), (1.643, 32), (1.657, 32), (1.668, 32),
           (1.676, 32)]
LEG_Z = [0.9, 0.82, 0.74, 0.64, 0.55, 0.475, 0.4, 0.34, 0.26, 0.17,
         0.095, 0.055, 0.03]
# canonical foot rows (factory-fixed geometry; see projection notes)
LEG_FOOT_ROWS = {0.095: (0.03, 0.032, 0.0), 0.055: (0.031, 0.045, -0.03),
                 0.03: (0.03, 0.058, -0.062)}
HEAD_CAP_Z = 1.684
PELVIS_CAP_Z = 0.772
SHOE_BELOW_Z = 0.06
TOE_CAP = [0.02, -0.1]
LEG_RING_SEGMENTS = 16
ARM_RING_SEGMENTS = 12
WELD_RINGS = {"neck": 24, "wrist": 12}

FACE_CANON = {"brow_z": 1.604, "eye_x": 0.0325, "eye_z": 1.578,
              "eyeball_centre_y": -0.0414, "eyeball_r": 0.0128,
              "iris_r": 0.0062, "mouth_z": 1.514, "pupil_r": 0.003}
MORPHS_CANON = [
    "Fac_Eye_Close", "Fac_Eye_L_Open", "Fac_Eye_R_Open",
    "Fac_Eye_L_Wink", "Fac_Eye_R_Wink", "Fac_Eye_HalfClose",
    "Fac_Eye_Sad", "Fac_Eye_Angry", "Fac_Eye_MidUp", "Fac_Eye_MidDown",
    "Fac_Eye_LowlidUp", "Fac_Ebr_Up", "Fac_Ebr_Down", "Fac_Ebr_Angry",
    "Fac_Ebr_Sad", "Fac_Ebr_Relax", "Fac_Mth_Aa", "Fac_Mth_Ii",
    "Fac_Mth_Uu", "Fac_Mth_Ee", "Fac_Mth_Oo", "Fac_Mth_Talk",
    "Fac_Mth_Laugh", "Fac_Mth_Shout", "Fac_Mth_Triangle",
    "Fac_Mth_Smile", "Fac_Mth_Open", "Fac_Mth_L_Up", "Fac_Mth_L_Down",
    "Fac_Mth_L_In", "Fac_Mth_L_Out", "Fac_Mth_R_Up", "Fac_Mth_R_Down",
    "Fac_Mth_R_In", "Fac_Mth_R_Out", "Fac_Pupil_Heart"]
PALETTE_CANON = {
    "Skin": [0.953, 0.851, 0.776, 1.0], "Lip": [0.72, 0.36, 0.42, 1.0],
    "Sclera": [0.949, 0.957, 1.0, 1.0], "Iris": [0.83, 0.07, 0.11, 1],
    "Pupil": [0.16, 0.02, 0.04, 1], "Lash": [0.1, 0.09, 0.12, 1],
    "Brow": [0.55, 0.52, 0.58, 1], "Teeth": [0.969, 0.969, 0.949, 1.0],
    "Mouth": [0.361, 0.141, 0.188, 1.0], "Hair": [0.905, 0.89, 0.94, 1],
    "Shoe": [0.063, 0.051, 0.078, 1.0]}
HAND_MECH_CANON = {"joint_curl_deg": [4.0, 5.0], "flare": 1.18,
                   "wrist_ring_segments": 12, "finger_ring_segments": 12,
                   "palm_length": 0.082, "palm_half_width": 0.036,
                   "palm_half_thick": 0.013}
PHALANGE_SPLIT = (0.46, 0.31, 0.23)  # canonical phalange proportions
FINGER_MAP = (("finger_01", "thumb"), ("finger_02", "index"),
              ("finger_03", "middle"), ("finger_04", "ring"),
              ("finger_05", "pinky"))
GARMENT_DEFAULT = {"bodice": "Skin", "sleeves": "none"}


def r5(x):
    return round(float(x), 5)


def interp(rows, x, cols):
    """Linear interp over rows sorted by row[0]; clamps at the ends.
    Returns the interpolated values for the given column indices."""
    if x <= rows[0][0]:
        return [rows[0][c] for c in cols]
    if x >= rows[-1][0]:
        return [rows[-1][c] for c in cols]
    for i in range(len(rows) - 1):
        a, b = rows[i], rows[i + 1]
        if a[0] <= x <= b[0]:
            t = 0.0 if b[0] == a[0] else (x - a[0]) / (b[0] - a[0])
            return [a[c] + t * (b[c] - a[c]) for c in cols]
    raise AssertionError("unreachable")


def ellipse_perimeter(a, b):
    if a <= 0 or b <= 0:
        return 0.0
    return math.pi * (3 * (a + b) - math.sqrt((3 * a + b) * (a + 3 * b)))


def rot_x_neg(v, ang):
    """Rotate v about the factory hand flex axis (-1, 0, 0) by ang rad
    (Rodrigues; mirrors build_character.build_hand's rot())."""
    ax = (-1.0, 0.0, 0.0)
    c, s = math.cos(ang), math.sin(ang)
    dot = ax[0] * v[0] + ax[1] * v[1] + ax[2] * v[2]
    cross = (ax[1] * v[2] - ax[2] * v[1],
             ax[2] * v[0] - ax[0] * v[2],
             ax[0] * v[1] - ax[1] * v[0])
    return tuple(v[i] * c + cross[i] * s + ax[i] * dot * (1 - c)
                 for i in range(3))


def finger_tip(base, axis, lengths, curl_deg):
    """The builder's finger path: j3 relative to the wrist."""
    d0 = axis
    d1 = rot_x_neg(d0, math.radians(curl_deg[0]))
    d2 = rot_x_neg(d1, math.radians(curl_deg[1]))
    tip = list(base)
    for d, ln in ((d0, lengths[0]), (d1, lengths[1]), (d2, lengths[2])):
        for i in range(3):
            tip[i] += d[i] * ln
    return tip


def solve_finger(base, axis, length_total, tip_target, curl_deg):
    """Scale the canonical phalange split so the curled tip lands at
    tip_target (distance from wrist). Bisection; deterministic."""
    def dist(scale):
        lengths = [s * length_total * scale for s in PHALANGE_SPLIT]
        tip = finger_tip(base, axis, lengths, curl_deg)
        return math.sqrt(sum(c * c for c in tip))
    lo, hi = 0.0, 4.0
    for _ in range(60):
        mid = (lo + hi) / 2.0
        if dist(mid) < tip_target:
            lo = mid
        else:
            hi = mid
    scale = (lo + hi) / 2.0
    return [r5(s * length_total * scale) for s in PHALANGE_SPLIT]


def convert(template, delta):
    sex = template["sex"]
    stature = float(delta["stature_m"])
    zs = stature / CANON_H
    # radial_scale defaults to z_scale: the template's proportions
    # are stature fractions, so the radial frame must follow the
    # target stature (a delta may override for deliberate radial
    # scaling, recorded in the projection).
    rs = float(delta.get("radial_scale", zs))
    ratios = template["ratios"]
    joints = template["joints"]
    proj = {"template_format": template["format"], "template_sex": sex,
            "canonical_frame_m": CANON_H, "z_scale": r5(zs),
            "radial_scale": rs, "notes": []}

    # ---- torso table z-warp -------------------------------------------
    # The template's stations (bust/waist/hip) are first-class; the
    # section table's own girth extrema do not always sit on them
    # (the table is a slice projection of the part kit — for the
    # male, its chest peak sits ~0.018 stature below the bust
    # station). Warp the table's z axis, piecewise-linearly, so its
    # extrema land on the stations; radii follow their z. Recorded
    # in the projection; skipped if it would not be monotonic.
    traw = sorted(template["torso_sections"], key=lambda r: r[0])

    def table_perim(row):
        return ellipse_perimeter(row[1], row[2])

    def extremum(rows, lo, hi, mode):
        cand = [r for r in rows if lo <= r[0] <= hi]
        pick = (max if mode == "max" else min)(cand, key=table_perim)
        return pick[0]

    warp_pts = [(traw[0][0], traw[0][0]),
                (extremum(traw, 0.48, 0.60, "max"),
                 ratios["hip_station"]),
                (extremum(traw, 0.58, 0.72, "min"),
                 ratios["waist_station"]),
                (extremum(traw, 0.70, 0.83, "max"),
                 ratios["bust_station"]),
                (traw[-1][0], traw[-1][0])]
    warp_pts.sort()
    mono = all(warp_pts[i + 1][1] > warp_pts[i][1]
               for i in range(len(warp_pts) - 1))
    if mono:
        def warp_z(z):
            return interp(warp_pts, z, (1,))[0]
        tsec = sorted(([warp_z(r[0])] + list(r[1:]) for r in traw),
                      key=lambda r: r[0])
        proj["torso_z_warp"] = [[r5(a), r5(b)] for a, b in warp_pts]
    else:
        tsec = traw
        proj["torso_z_warp"] = None
        proj["notes"].append("torso z-warp skipped: control points "
                             "not monotonic for this template")

    def torso_at(z_c):
        rx, ry, cy = interp(tsec, z_c / CANON_H, (1, 2, 4))
        return [r5(z_c), r5(rx * CANON_H), r5(ry * CANON_H),
                r5(cy * CANON_H)]

    torso = [torso_at(z) for z in TORSO_Z]
    nb = template["neck_band"]
    # the neck landmark (an extent band over the oracle's Neck part)
    # is anchored like the other stations: the neck_band slice is
    # the converter's neck source, scaled to the landmark girth
    neck_factor = ratios["neck_girth"] / ellipse_perimeter(
        nb["rx"], nb["ry"])
    torso[0] = [r5(TORSO_Z[0]),
                r5(nb["rx"] * CANON_H * neck_factor),
                r5(nb["ry"] * CANON_H * neck_factor), torso[0][3]]
    proj["notes"].append(
        "torso top row radii from the template neck_band (station "
        "z=%.4f); torso/pelvis cy from the template y_off (canonical "
        "specs carry cy=0)" % nb["z"])
    pelvis = [torso_at(z) for z in PELVIS_Z]

    # ---- station anchoring -------------------------------------------
    # The template carries the station girths (bust/waist/hip) as
    # first-class measured quantities alongside the section table;
    # the two are not perfectly consistent (the table is a slice
    # projection of the part kit). Anchor the loft to the station
    # girths: scale torso+pelvis radii by ratio/table girth at each
    # station, cos^2 falloff over +/-0.045 stature. Factors are
    # recorded — this is a projection choice, not a silent edit.
    def table_girth_at(station_frac):
        z_c = station_frac * CANON_H
        rows = sorted(torso + pelvis, key=lambda r: r[0])
        rx, ry = interp(rows, z_c, (1, 2))
        return ellipse_perimeter(rx, ry) / CANON_H

    anchors = {}
    for name, skey, gkey in (("bust", "bust_station", "bust_girth"),
                             ("waist", "waist_station", "waist_girth"),
                             ("hip", "hip_station", "hip_girth")):
        sf = ratios[skey]
        target = ratios[gkey]
        if name == "bust":
            # the factory adds its bust displacement on top of the
            # loft (amp from the template's breast projection depth);
            # anchor the loft to landmark minus the displacement's
            # modelled girth contribution (front-side depth growth,
            # gaussian efficiency 0.8 — calibrated on the control
            # route: model 0.0303 vs measured 0.0245 fraction)
            amp_f = (ratios.get("breast_amp_depth") or 0.0)
            if amp_f > 0:
                rx_s, ry_s = interp(tsec, sf, (1, 2))
                contrib = 0.8 * (
                    ellipse_perimeter(rx_s, ry_s + amp_f / 2)
                    - ellipse_perimeter(rx_s, ry_s))
                target = target - contrib
                anchors["bust_displacement_contribution"] = r5(contrib)
        factor = target / table_girth_at(sf)
        anchors[name] = {"station_frac": r5(sf), "factor": r5(factor)}
        for rows in (torso, pelvis):
            for row in rows:
                d = abs(row[0] / CANON_H - sf)
                if d < 0.045:
                    w = math.cos(math.pi / 2 * d / 0.045) ** 2
                    f = 1.0 + (factor - 1.0) * w
                    row[1] = r5(row[1] * f)
                    row[2] = r5(row[2] * f)
    anchors["neck"] = {"station_frac": r5(nb["z"]),
                       "factor": r5(neck_factor)}
    proj["station_anchors"] = anchors

    # ---- limb profile anchoring ---------------------------------------
    # Same treatment for the limb station profiles: each profile is
    # scaled (smoothly, around its band's widest station) so its
    # band girth equals the template's gated band landmark — the
    # oracle's band extents run a few percent over the slice
    # perimeters (offset cross-sections union over the band), a
    # systematic the profile alone does not carry. The shank has
    # two landmarks (calf, ankle) on one profile: piecewise factors.
    def bandmax_perim(stations, t0, t1):
        ss = sorted(stations)
        return max(ellipse_perimeter(*interp(ss, t, (1, 2)))
                   for t in [t0 + (t1 - t0) * i / 25 for i in range(26)])

    def anchor_profile(stations, factor, t_star, half_width):
        out = []
        for t, ru, rw in stations:
            d = abs(t - t_star)
            if d < half_width:
                w = math.cos(math.pi / 2 * d / half_width) ** 2
                f = 1.0 + (factor - 1.0) * w
            else:
                f = 1.0
            out.append([t, ru * f, rw * f])
        return out

    def band_argmax(stations, t0, t1):
        ss = sorted(stations)
        return max((ellipse_perimeter(*interp(ss, t, (1, 2))), t)
                   for t in [t0 + (t1 - t0) * i / 25
                             for i in range(26)])[1]

    ls = template["limb_stations"]
    prof_anchors = {}
    anchored = {}
    for seg, gkey, band, hw in (
            ("upper_arm", "upper_arm_girth", (0.35, 0.65), 0.35),
            ("forearm", "forearm_girth", (0.35, 0.65), 0.35),
            ("thigh", "thigh_girth", (0.35, 0.6), 0.30)):
        F = ratios[gkey] / bandmax_perim(ls[seg], *band)
        t_star = band_argmax(ls[seg], *band)
        anchored[seg] = anchor_profile(ls[seg], F, t_star, hw)
        prof_anchors[seg] = {"factor": r5(F), "t_star": r5(t_star)}
    sh = sorted(ls["shank"])
    F_calf = ratios["calf_girth"] / bandmax_perim(sh, 0.1, 0.6)
    F_ankle = ratios["ankle_girth"] / bandmax_perim(sh, 0.85, 1.0)
    f_pts = [(0.0, 1.0), (0.3, F_calf), (0.925, F_ankle),
             (1.0, F_ankle)]
    anchored["shank"] = [
        [t, ru * interp(f_pts, t, (1,))[0],
         rw * interp(f_pts, t, (1,))[0]] for t, ru, rw in sh]
    prof_anchors["shank"] = {"calf_factor": r5(F_calf),
                             "ankle_factor": r5(F_ankle)}
    proj["profile_anchors"] = prof_anchors

    # ---- head: radii resampled at canonical stations ---------------
    hsec = sorted(template["head_sections"], key=lambda r: r[0])
    head = []
    for z_c, n in HEAD_ZN:
        rx, ry, cy = interp(hsec, z_c / CANON_H, (1, 2, 4))
        head.append([r5(z_c), r5(rx * CANON_H), r5(ry * CANON_H),
                     r5(cy * CANON_H), n])

    # ---- legs: radii from the thigh/shank station profiles ---------
    hip_j, knee_j, ankle_j = (joints["hip_L"], joints["knee_L"],
                              joints["ankle_L"])

    def z_profile(seg_a, seg_b, stations):
        pts = []
        for t, ru, rw in stations:
            z = seg_a[2] + t * (seg_b[2] - seg_a[2])
            pts.append((z, ru, rw))
        return sorted(pts)

    leg_profile = (z_profile(hip_j, knee_j, anchored["thigh"])
                   + z_profile(knee_j, ankle_j, anchored["shank"]))
    leg_profile.sort(key=lambda p: p[0])
    leg_secs = []
    for z_c in LEG_Z:
        f = z_c / CANON_H
        if f >= ankle_j[2]:
            rx, ry = interp(leg_profile, f, (1, 2))
            leg_secs.append([r5(z_c), r5(rx * CANON_H),
                             r5(ry * CANON_H), 0.0])
        else:
            rx, ry, cy = LEG_FOOT_ROWS[z_c]
            leg_secs.append([r5(z_c), r5(rx), r5(ry), r5(cy)])
    proj["notes"].append(
        "leg rows below the template ankle station carry the canonical "
        "foot rows (factory-fixed foot geometry; see fixed deltas)")
    hip_x = r5(abs(hip_j[0]) * CANON_H)
    leg = {"hip_x": hip_x, "ring_segments": LEG_RING_SEGMENTS,
           "sections": leg_secs, "shoe_below_z": SHOE_BELOW_Z,
           "toe_cap": TOE_CAP}

    # ---- arms: joints + girth-equivalent radii ----------------------
    S = [r5(v * CANON_H) for v in joints["shoulder_L"]]
    E = [r5(v * CANON_H) for v in joints["elbow_L"]]
    W = [r5(v * CANON_H) for v in joints["wrist_L"]]

    def station_radius(stations, t):
        ru, rw = interp(sorted(stations), t, (1, 2))
        return ellipse_perimeter(ru, rw) / (2.0 * math.pi) * CANON_H

    ua = anchored["upper_arm"]
    fa = anchored["forearm"]
    radii = [r5(station_radius(ua, t)) for t in (0.0, 1 / 3, 2 / 3, 1.0)]
    radii += [r5(station_radius(fa, t)) for t in (0.25, 0.5, 0.75, 1.0)]
    arm = {"shoulder": S, "elbow": E, "wrist": W, "radii": radii,
           "ring_segments": ARM_RING_SEGMENTS}
    proj["notes"].append(
        "arm radii are girth-equivalent circle radii of the template "
        "elliptical stations (the factory arm is a circular tube)")

    # ---- hand: emitted in metres at the target stature -------------
    # (build_character does not scale the hand spec; the fleet's
    # per-character hand specs are authored at build size.)
    wrist_f = joints["wrist_L"]
    fingers = {}
    for tkey, fname in FINGER_MAP:
        fd = template["hand"]["fingers"][tkey]
        axis = fd["axis"]
        n = math.sqrt(sum(c * c for c in axis))
        axis = [c / n for c in axis]
        base_f = [fd["centroid"][i] - axis[i] * fd["length"] / 2.0
                  for i in range(3)]
        base = [(base_f[i] - wrist_f[i]) * stature for i in range(3)]
        lengths = solve_finger(base, axis, fd["length"] * stature,
                               fd["tip_dist"] * stature,
                               HAND_MECH_CANON["joint_curl_deg"])
        fingers[fname] = {
            "base": [r5(v) for v in base],
            "dir": [r5(v) for v in axis],
            "lengths": lengths,
            "radius": r5(fd["radius"] * stature)}
    hand = dict(HAND_MECH_CANON)
    hand["fingers"] = fingers
    proj["notes"].append(
        "hand emitted in metres at the target stature (the builder "
        "does not scale the hand); phalange lengths solved per finger "
        "so the curled tip lands on the template tip_dist")

    # ---- bust --------------------------------------------------------
    amp_depth = ratios.get("breast_amp_depth") or 0.0
    bust = {"amp": r5(amp_depth * stature
                      * float(delta.get("bust_amp_scale", 1.0))),
            "sigma": r5(delta.get("bust_sigma", 0.05)),
            "z": r5(ratios["bust_station"] * CANON_H)}
    bust_param = {"amp_canon": bust["amp"], "m_min": 0.5, "m_max": 1.5}

    # ---- fixed-frame deltas (named, never hidden) --------------------
    fixed = {}

    def frac_delta(name, template_frac, canon_frac):
        fixed[name] = {"template": r5(template_frac),
                       "factory_frame": r5(canon_frac),
                       "delta_frac": r5(template_frac - canon_frac)}

    frac_delta("head_height", ratios["head_height"],
               (1.676 - 1.452 + 0.010) / CANON_H)
    frac_delta("hip_height", ratios["hip_height"], 0.885 / CANON_H)
    frac_delta("knee_height", ratios["knee_height"], 0.475 / CANON_H)
    frac_delta("ankle_height", ratios["ankle_height"], 0.095 / CANON_H)
    frac_delta("crotch_y", ratios["crotch"], PELVIS_Z[-1] / CANON_H)
    frac_delta("hip_breadth", 2 * abs(joints["hip_L"][0]),
               2 * 0.088 / CANON_H)
    thigh_c = math.dist((0.088, 0, 0.885), (0.096, 0, 0.475)) / CANON_H
    shank_c = math.dist((0.096, 0, 0.475), (0.100, 0.004, 0.095)) / CANON_H
    frac_delta("thigh_len", ratios["thigh_len"], thigh_c)
    frac_delta("shank_len", ratios["shank_len"], shank_c)
    foot = template["foot"]
    frac_delta("foot_len", foot["length"], 0.152 / CANON_H)
    frac_delta("foot_height", foot["height"],
               (0.095 + 0.045) / CANON_H)
    proj["fixed_frame_deltas"] = fixed
    proj["notes"].append(
        "fixed_frame_deltas: landmarks the canonical skeleton/frame "
        "governs (bone pivots and lengths, hip joint breadth, head "
        "vertical extent, pelvis bottom row, factory foot). The "
        "gate checks these against "
        "the canonical frame (control build), with the template "
        "delta named here — the factory foot in particular is a "
        "shorter proportion system than the template's (foot_len "
        "delta ~-0.033 frac); forcing it would slab the loft foot. "
        "The foot_len factory value above is derived from the "
        "canonical foot rows; the gate's control build carries the "
        "measured value.")
    proj["definition_notes"] = {
        "shoulder_breadth": {
            "template_ratio_part_centroid":
                r5(ratios["shoulder_breadth"]),
            "gate_joint_breadth":
                r5(2 * abs(joints["shoulder_L"][0])),
            "note": "the template ratio is the distance between the "
                    "oracle's deltoid part centroids; the factory has "
                    "no deltoid part — the gate uses the joint "
                    "breadth, the quantity the converter transfers"},
        "hip_breadth": {
            "template_ratio_part_centroid": r5(ratios["hip_breadth"]),
            "gate_joint_breadth": r5(2 * abs(joints["hip_L"][0])),
            "note": "same treatment; for the hip the two definitions "
                    "nearly coincide (hip part centroid sits at the "
                    "joint)"}}

    palette = dict(PALETTE_CANON)
    palette.update(delta.get("palette", {}))
    garment1 = dict(GARMENT_DEFAULT)
    garment1.update(delta.get("garment1", {}))
    garment2 = dict(GARMENT_DEFAULT)
    garment2.update(delta.get("garment2", {}))

    spec = {
        "character": delta["character"],
        "record": "foundry-spec/1 derived by template_to_spec.py "
                  "(proportion-template/1 + foundry-delta/1)",
        "units": "metres, Blender Z-up, front = -Y, character-left = +X",
        "height": stature,
        "z_scale": r5(zs),
        "radial_scale": rs,
        "torso_sections": torso,
        "pelvis_sections": pelvis,
        "head_sections": head,
        "head_cap_z": HEAD_CAP_Z,
        "pelvis_cap_z": PELVIS_CAP_Z,
        "leg": leg,
        "arm": arm,
        "hand": hand,
        "face": dict(FACE_CANON),
        "bust": bust,
        "bust_param": bust_param,
        "morphs": list(MORPHS_CANON),
        "palette": palette,
        "garment1": garment1,
        "garment2": garment2,
        "hair_style": delta.get("hair_style", "waves"),
        "weld_rings": dict(WELD_RINGS),
        "proportion_projection": proj,
    }
    return spec


def main(argv):
    if len(argv) != 4:
        print(__doc__)
        return 2
    template = json.load(open(argv[1]))
    delta = json.load(open(argv[2]))
    if template.get("format") != "proportion-template/1":
        print("template_to_spec: not a proportion-template/1 spec",
              file=sys.stderr)
        return 1
    if delta.get("format") != "foundry-delta/1":
        print("template_to_spec: not a foundry-delta/1 delta",
              file=sys.stderr)
        return 1
    spec = convert(template, delta)
    with open(argv[3], "w") as f:
        json.dump(spec, f, indent=1, sort_keys=True)
        f.write("\n")
    print("template_to_spec: %s (z_scale %.5f) -> %s"
          % (spec["character"], spec["z_scale"], argv[3]))
    return 0


if __name__ == "__main__":
    sys.exit(main(sys.argv))
