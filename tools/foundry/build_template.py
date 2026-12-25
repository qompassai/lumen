#!/usr/bin/env python3
"""build_template.py — proportion-template builder (estate-authored).

Blender --python build_template.py -- <spec.json> <stature_m> <out_stem>

Consumes a proportion-template/1 spec (statute-normalized parameters
measured from the oracle FBX by tools/measure.py) and authors:
  * the oracle's part kit as estate geometry (lofted elliptical rings,
    foundry section idiom) — Torso split as Hips/Stomach/Chest, Neck,
    Head, Breast (female), Shoulder, Upper_Arm, Lower_Arm, Elbow, Hand,
    Finger_01..05, Upper_Leg, Lower_Leg, Knee, Feet, per side;
  * a canonical armature whose joints sit at the measured joint centres;
  * parts bone-parented to their bones (rigid template parts);
and writes <out_stem>.blend + <out_stem>.glb. No oracle geometry is read
by this script — the spec is the only input (clean-room rule).
"""
import json
import math
import sys

import bpy
from mathutils import Vector

argv = sys.argv[sys.argv.index("--") + 1:]
SPEC_PATH, STATURE, OUT_STEM = argv[0], float(argv[1]), argv[2]
spec = json.load(open(SPEC_PATH))
S = STATURE  # metres per stature unit


def V(p):
    return Vector((p[0] * S, p[1] * S, p[2] * S))


def mirror(p):
    return [-p[0], p[1], p[2]]


J = spec["joints"]

# ---------------------------------------------------------------- meshes
def make_mesh(name, verts, faces):
    me = bpy.data.meshes.new(name)
    me.from_pydata([tuple(v) for v in verts], [], faces)
    me.update()
    for poly in me.polygons:
        poly.use_smooth = True
    ob = bpy.data.objects.new(name, me)
    bpy.context.scene.collection.objects.link(ob)
    return ob


def loft(name, rings, segments=24, cap_start=True, cap_end=True):
    """rings: list of (centre Vector, u Vector, w Vector, ru, rw).
    u/w are unit basis vectors of the ring plane."""
    verts, faces = [], []
    for centre, u, w, ru, rw in rings:
        for i in range(segments):
            th = 2 * math.pi * i / segments
            verts.append(centre + u * (ru * math.cos(th)) + w * (rw * math.sin(th)))
    nr = len(rings)
    for r in range(nr - 1):
        for i in range(segments):
            a = r * segments + i
            b = r * segments + (i + 1) % segments
            c = (r + 1) * segments + (i + 1) % segments
            d = (r + 1) * segments + i
            faces.append((a, b, c, d))
    if cap_start:
        c0 = rings[0][0] - (rings[1][0] - rings[0][0]).normalized() * 0.004 * S
        idx = len(verts)
        verts.append(c0)
        for i in range(segments):
            faces.append((idx, (i + 1) % segments, i))
    if cap_end:
        c1 = rings[-1][0] + (rings[-1][0] - rings[-2][0]).normalized() * 0.004 * S
        idx = len(verts)
        verts.append(c1)
        base = (nr - 1) * segments
        for i in range(segments):
            faces.append((idx, base + i, base + (i + 1) % segments))
    return make_mesh(name, verts, faces)


def ellipsoid(name, centre, radii, lat=14, lon=24):
    verts, faces = [], []
    cx, cy, cz = centre
    rx, ry, rz = radii
    for j in range(lat + 1):
        phi = -math.pi / 2 + math.pi * j / lat
        for i in range(lon):
            th = 2 * math.pi * i / lon
            verts.append(Vector((
                cx + rx * math.cos(phi) * math.cos(th),
                cy + ry * math.cos(phi) * math.sin(th),
                cz + rz * math.sin(phi),
            )))
    for j in range(lat):
        for i in range(lon):
            a = j * lon + i
            b = j * lon + (i + 1) % lon
            c = (j + 1) * lon + (i + 1) % lon
            d = (j + 1) * lon + i
            faces.append((a, b, c, d))
    return make_mesh(name, verts, faces)


def z_rings(sections, z_lo=None, z_hi=None):
    """Estate-frame section rows [z, rx, ry, x_off, y_off] -> loft rings."""
    out = []
    for z, rx, ry, xo, yo in sections:
        if z_lo is not None and z < z_lo - 1e-9:
            continue
        if z_hi is not None and z > z_hi + 1e-9:
            continue
        out.append((Vector((xo * S, yo * S, z * S)),
                    Vector((1, 0, 0)), Vector((0, 1, 0)), rx * S, ry * S))
    return out


def seg_rings(A, B, stations, segments=16, flat_first=False, extend=(0.0, 0.0)):
    A, B = V(A), V(B)
    d = B - A
    up = Vector((0, 0, 1)) if abs(d.normalized().z) < 0.95 else Vector((0, 1, 0))
    u = d.cross(up).normalized()
    w = d.cross(u).normalized()
    # densify the station profile to 0.05 steps (linear in radii): the
    # instrument's band reads take max extents over windows, and a
    # 6-ring loft has no verts inside most windows — the band then reads
    # whichever single ring falls in it, not the authored profile
    # (ankle_girth -12% on both sexes, gate round 2).
    # extend=(pre, post): continue the tube past the A/B joints at the
    # end stations' radii. The spec joints ARE fraction-centroids of
    # the oracle tubes (top/bottom 12% slabs), and the oracle tubes
    # continue past them; a loft starting AT the joint puts the whole
    # slab below it and the joint re-reads low (thigh/shank_len -3.8%,
    # gate round 3). 0.06 = the slab half-thickness at uniform density.
    dense = []
    ts = [s[0] for s in stations]
    t = -extend[0]
    while t <= 1.0 + extend[1] + 1e-9:
        j = max(0, min(len(stations) - 2, next(
            (k for k in range(len(stations) - 1) if ts[k + 1] >= t),
            len(stations) - 2)))
        t0, t1 = ts[j], ts[j + 1]
        f = 0.0 if t1 == t0 else min(1.0, max(0.0, (t - t0) / (t1 - t0)))
        ru = stations[j][1] + f * (stations[j + 1][1] - stations[j][1])
        rw = stations[j][2] + f * (stations[j + 1][2] - stations[j][2])
        dense.append((t, ru, rw))
        t = round(t + 0.05, 10)
    rings = [(A + d * t, u, w, ru * S, rw * S) for t, ru, rw in dense]
    if flat_first:
        # horizontal first ring: on a tilted discrete ring the
        # instrument's top-fraction centroid selects the ring's high
        # arc and reads outward of the joint (hip_breadth, gate round 1)
        c0, _, _, ru0, rw0 = rings[0]
        rings[0] = (c0, Vector((1, 0, 0)), Vector((0, 1, 0)), ru0, rw0)
    return rings


# ---------------------------------------------------------------- build
bpy.ops.wm.read_factory_settings(use_empty=True)
mat = bpy.data.materials.new("Template")
mat.diffuse_color = (0.62, 0.64, 0.68, 1.0)

parts = {}  # name -> (object, bone_name)

def register(name, ob, bone):
    ob.data.materials.append(mat)
    parts[name] = (ob, bone)

# torso split boundaries (estate z fractions)
bnd = spec["torso_part_bounds"]
b1 = (bnd["Hips"]["hi"][2] + bnd["Stomach"]["lo"][2]) / 2
b2 = (bnd["Stomach"]["hi"][2] + bnd["Chest"]["lo"][2]) / 2
torso = spec["torso_sections"]
register("Hips", loft("Hips", z_rings(torso, None, b1), 24), "hips")
register("Stomach", loft("Stomach", z_rings(torso, b1, b2), 24), "spine")
register("Chest", loft("Chest", z_rings(torso, b2, None), 24), "chest")

# neck: 3 rings across its bounds
nb = spec["neck_band"]
nlo, nhi = bnd["Neck"]["lo"][2], bnd["Neck"]["hi"][2]
neck_rings = []
for i, zz in enumerate((nlo, (nlo + nhi) / 2, nhi)):
    f = 0.92 if i != 1 else 1.0
    neck_rings.append((Vector((0, -0.0, zz * S)), Vector((1, 0, 0)),
                       Vector((0, 1, 0)), nb["rx"] * S * f, nb["ry"] * S * f))
# neck y offset from band centre: use the neck joint y
neck_y = J["neck"][1] * S
neck_rings = [(Vector((c.x, neck_y, c.z)), u, w, ru, rw) for c, u, w, ru, rw in neck_rings]
register("Neck", loft("Neck", neck_rings, 20), "neck")

# head loft with the cap allowance budgeted: loft() extends caps 0.004
# stature past the end rings, so the rings are remapped into
# [base+cap, crown-cap] and head_base/crown land exactly (gate round 1:
# uncapped, head_height read +5% on both sexes).
_hs = [list(r) for r in spec["head_sections"]]
_cap = 0.004
_z0, _z1 = _hs[0][0], _hs[-1][0]
for _r in _hs:
    _r[0] = _z0 + _cap + (_r[0] - _z0) * (_z1 - _z0 - 2 * _cap) / (_z1 - _z0)
register("Head", loft("Head", z_rings(_hs), 24), "head")

if "breast" in spec:
    for s in ("l", "r"):
        br = spec["breast"][s]
        c = V(br["box_centre"])
        sz = br["size"]
        ob = ellipsoid(f"Breast_{s.upper()}", c,
                       (sz[0] * S / 2, sz[1] * S / 2, sz[2] * S / 2))
        register(f"Breast_{s.upper()}", ob, "chest")

for side in ("L", "R"):
    sgn = 1 if side == "L" else -1
    pick = (lambda p: p) if side == "L" else mirror
    sh_c = V(pick(spec["joint_parts"]["shoulder_centroid_L"]))
    sh_sz = spec["joint_parts"]["shoulder_size"]
    register(f"Shoulder_{side}",
             ellipsoid(f"Shoulder_{side}", sh_c,
                       (sh_sz[0] * S / 2, sh_sz[1] * S / 2, sh_sz[2] * S / 2)),
             f"shoulder.{side}")
    sh, el, wr, tip = (V(pick(J[f"{k}_L"])) for k in
                       ("shoulder", "elbow", "wrist", "fingertip"))
    st = spec["limb_stations"]
    register(f"Upper_Arm_{side}",
             loft(f"Upper_Arm_{side}", seg_rings(pick(J["shoulder_L"]), pick(J["elbow_L"]), st["upper_arm"]), 16),
             f"upper_arm.{side}")
    register(f"Lower_Arm_{side}",
             loft(f"Lower_Arm_{side}", seg_rings(pick(J["elbow_L"]), pick(J["wrist_L"]), st["forearm"]), 16),
             f"forearm.{side}")
    esz = spec["joint_parts"]["elbow_size"]
    register(f"Elbow_{side}",
             ellipsoid(f"Elbow_{side}", el, (esz[0] * S / 2, esz[1] * S / 2, esz[2] * S / 2)),
             f"upper_arm.{side}")
    # hand: palm loft wrist -> palm end, then fingers
    axis = (tip - wr)
    axis_n = axis.normalized()
    fingers = spec["hand"]["fingers"]
    max_finger = max(f["length"] for f in fingers.values())
    palm_len = (spec["ratios"]["hand_len"] - max_finger) * S
    palm_end = wr + axis_n * palm_len
    pw = spec["hand"]["palm_size"][0] * S / 2
    pt = spec["hand"]["palm_size"][1] * S / 2
    up = Vector((0, 0, 1)) if abs(axis_n.z) < 0.95 else Vector((0, 1, 0))
    u = axis.cross(up).normalized()
    w = axis.cross(u).normalized()
    wrist_r = st["forearm"][-1]
    palm_rings = [
        (wr, u, w, wrist_r[1] * S, wrist_r[2] * S),
        (wr + axis_n * palm_len * 0.5, u, w, pw, pt),
        (palm_end, u, w, pw * 0.92, pt * 0.9),
    ]
    register(f"Hand_{side}", loft(f"Hand_{side}", palm_rings, 12), f"hand.{side}")
    for fname, f in fingers.items():
        role = "Finger_" + fname.split("_")[1]
        ax = Vector(f["axis"]) if side == "L" else Vector((-f["axis"][0], f["axis"][1], f["axis"][2]))
        if ax.dot(axis_n) < 0:
            ax = -ax
        ax = ax.normalized()
        # place the tip RING on the measured wrist->tip sphere minus
        # the loft cap allowance (spec tip_dist): the oracle finger
        # centroid is not the segment midpoint, and centroid placement
        # over-lengthened the hand (hand_len, gate round 1); the cap
        # centre then lands on the sphere (round 2: +3.5% female from
        # the unbudgeted cap)
        tipv = wr + ax * ((f["tip_dist"] - 0.004) * S)
        base = tipv - ax * (f["length"] * S)
        r = f["radius"] * S
        rings = [(base, u, w, r, r),
                 (base + ax * f["length"] * S * 0.55, u, w, r * 0.85, r * 0.85),
                 (tipv, u, w, r * 0.45, r * 0.45)]
        register(f"{role}_{side}", loft(f"{role}_{side}", rings, 10), f"hand.{side}")
    # leg
    hip, knee, ank = (V(pick(J[f"{k}_L"])) for k in ("hip", "knee", "ankle"))
    register(f"Upper_Leg_{side}",
             loft(f"Upper_Leg_{side}", seg_rings(pick(J["hip_L"]), pick(J["knee_L"]), st["thigh"], flat_first=True, extend=(0.06, 0.0)), 16),
             f"thigh.{side}")
    register(f"Lower_Leg_{side}",
             loft(f"Lower_Leg_{side}", seg_rings(pick(J["knee_L"]), pick(J["ankle_L"]), st["shank"], extend=(0.0, 0.06)), 16),
             f"shin.{side}")
    ksz = spec["joint_parts"]["knee_size"]
    register(f"Knee_{side}",
             ellipsoid(f"Knee_{side}", knee, (ksz[0] * S / 2, ksz[1] * S / 2, ksz[2] * S / 2)),
             f"thigh.{side}")
    # foot: loft heel -> toe along -Y at ankle x. Ring heights key off
    # the measured dorsum height (spec foot.height), not the ankle
    # joint: the oracle dorsum peaks well above the ankle on the male
    # (foot_height, gate round 1: -27% keyed to the ankle, +16% on the
    # female). Ring span budgets the loft caps (foot_len +5%).
    ft = spec["foot"]
    L = ft["length"] * S - 2 * 0.004 * S
    Hf = ft["height"] * S
    W = ft["width"] * S
    heel_y = ank.y + L * ft["ankle_along_frac"]
    cx = ank.x
    def fring(y, cz, rx, rz):
        return (Vector((cx, y, cz)), Vector((1, 0, 0)), Vector((0, 0, 1)), rx, rz)
    foot_rings = [
        fring(heel_y, Hf * 0.34, W * 0.30, Hf * 0.34),
        fring(ank.y, Hf * 0.58, W * 0.33, Hf * 0.42),
        fring(ank.y - L * (1 - ft["ankle_along_frac"]) * 0.55, Hf * 0.24, W * 0.36, Hf * 0.24),
        fring(heel_y - L, Hf * 0.15, W * 0.33, Hf * 0.15),
    ]
    register(f"Feet_{side}", loft(f"Feet_{side}", foot_rings, 16), f"foot.{side}")

# ---------------------------------------------------------------- armature
arm_data = bpy.data.armatures.new("TemplateArmature")
arm = bpy.data.objects.new("TemplateArmature", arm_data)
bpy.context.scene.collection.objects.link(arm)
bpy.context.view_layer.objects.active = arm
arm.select_set(True)
bpy.ops.object.mode_set(mode="EDIT")

def bone(name, head, tail, parent=None):
    b = arm_data.edit_bones.new(name)
    b.head = V(head) if not isinstance(head, Vector) else head
    b.tail = V(tail) if not isinstance(tail, Vector) else tail
    if parent:
        b.parent = arm_data.edit_bones[parent]
    return b

pelvis, spine_j, chest_j, neck_j, crown = (J[k] for k in ("pelvis", "spine", "chest", "neck", "crown"))
neck_top = [neck_j[0], neck_j[1], neck_j[2] + (crown[2] - neck_j[2]) * 0.45]
bone("hips", pelvis, spine_j)
bone("spine", spine_j, chest_j, "hips")
bone("chest", chest_j, neck_j, "spine")
bone("neck", neck_j, neck_top, "chest")
bone("head", neck_top, crown, "neck")
for side in ("L", "R"):
    pick = (lambda p: p) if side == "L" else mirror
    shz = [0.0, chest_j[1], J["shoulder_L"][2]]
    bone(f"shoulder.{side}", shz, pick(J["shoulder_L"]), "chest")
    bone(f"upper_arm.{side}", pick(J["shoulder_L"]), pick(J["elbow_L"]), f"shoulder.{side}")
    bone(f"forearm.{side}", pick(J["elbow_L"]), pick(J["wrist_L"]), f"upper_arm.{side}")
    bone(f"hand.{side}", pick(J["wrist_L"]), pick(J["fingertip_L"]), f"forearm.{side}")
    bone(f"thigh.{side}", pick(J["hip_L"]), pick(J["knee_L"]), "hips")
    bone(f"shin.{side}", pick(J["knee_L"]), pick(J["ankle_L"]), f"thigh.{side}")
    ank = V(pick(J["ankle_L"]))
    ft = spec["foot"]
    toe = Vector((ank.x, ank.y - ft["length"] * S * (1 - ft["ankle_along_frac"]), ank.z * 0.4))
    bone(f"foot.{side}", ank, toe, f"shin.{side}")
bpy.ops.object.mode_set(mode="OBJECT")

# Skin parts to the armature: every vertex of a part carries weight 1.0
# on the part's bone (rigid template parts) via an Armature modifier —
# the canonical skinning route, and the one the glTF exporter carries as
# a skin. (Bone-parenting objects was tried first and displaced parts:
# the evaluated transform did not cancel the bone rest matrix — see
# RECORD.md, cure log 2026-12-19.)
arm.update_tag()
bpy.context.view_layer.update()
for name, (ob, bone_name) in parts.items():
    vg = ob.vertex_groups.new(name=bone_name)
    vg.add(list(range(len(ob.data.vertices))), 1.0, "REPLACE")
    mod = ob.modifiers.new("TemplateArmature", "ARMATURE")
    mod.object = arm

bpy.context.view_layer.update()
bpy.ops.wm.save_as_mainfile(filepath=OUT_STEM + ".blend")
bpy.ops.export_scene.gltf(filepath=OUT_STEM + ".glb", export_format="GLB")
print(f"BUILT {spec['sex']} stature={STATURE} parts={len(parts)} bones={len(arm_data.bones)}")
