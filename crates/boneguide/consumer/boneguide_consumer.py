"""Bone Guide consumer: apply a `boneguide-rig/1` specification to a
live Blender scene and read it back byte-identically.

Dual usability, by construction:

* The spec is the code surface — `apply_rig` creates/updates exactly
  the bones, parents, connections, bases, control assignments and
  persistent `bone_guide_id` / `bone_guide_id_sibling` properties the
  rig names, and `read_rig` re-reads them into the same text.
* The by-hand surface stays available against the same state: the
  scene objects are ordinary Blender bones carrying the original
  add-on's own custom properties, so the original modal tool (or any
  hand editing) works on them unchanged, and `snapshot_guide` exports
  the live armature as a `boneguide-guide/1` snapshot so hand work
  re-enters the spec world (the crate's `detect` then derives the
  chain data from it).

Run inside Blender (the estate full build). No add-on registration;
import the module and call the functions, or run the verification
entry at the bottom via `--python`.
"""

import math

import bpy
from mathutils import Vector

EPSILON = 1e-8
EPSILON_SQ = EPSILON * EPSILON
PARALLEL_SIN_SQ = 1e-8
WIDGET_COLLECTION_NAME = "boneGuide_widgets"
WIDGET_OBJECT_NAME = "boneGuide_control"
WIDGET_MESH_NAME = "boneGuide_control_mesh"
WIDGET_PROPERTY = "bone_guide_widget"
ID_PROPERTY = "bone_guide_id"
SIBLING_ID_PROPERTY = "bone_guide_id_sibling"
CIRCLE_SEGMENTS = 24


# ----------------------------------------------------------------------
# Text format (mirrors the crate's boneguide-rig/1 and -guide/1)
# ----------------------------------------------------------------------


def _unescape(text):
    out = []
    i = 0
    while i < len(text):
        ch = text[i]
        if ch != "\\":
            out.append(ch)
            i += 1
            continue
        nxt = text[i + 1]
        out.append({"\\": "\\", "s": " ", "e": "=", "n": "\n"}[nxt])
        i += 2
    return "".join(out)


def _escape(name):
    out = []
    for ch in name:
        if ch == "\\":
            out.append("\\\\")
        elif ch == " ":
            out.append("\\s")
        elif ch == "=":
            out.append("\\e")
        elif ch == "\n":
            out.append("\\n")
        else:
            out.append(ch)
    return "".join(out)


def _fmt(value):
    # Canonical form, mirroring the crate's fmt_coord: values that
    # round to zero at six decimals are written as positive zero.
    if abs(value) < 0.0000005:
        value = 0.0
    return f"{value:.6f}"


def _fmt_vec(v):
    return f"({_fmt(v.x)},{_fmt(v.y)},{_fmt(v.z)})"


def _parse_vec(text):
    inner = text[1:-1]
    x, y, z = (float(part) for part in inner.split(","))
    return Vector((x, y, z))


def _fields(line):
    result = {}
    for part in line.split(" "):
        key, _, value = part.partition("=")
        result[key] = value
    return result


def _opt_name(value):
    return None if value == "none" else _unescape(value)


def parse_rig(text):
    lines = text.splitlines()
    if not lines or lines[0] != "boneguide-rig/1":
        raise ValueError("expected boneguide-rig/1 header")
    rig = {"bones": []}
    for line in lines[1:]:
        if line.startswith("armature="):
            rig["armature"] = _unescape(line[len("armature="):])
        elif line.startswith("skipped="):
            rig["skipped"] = int(line[len("skipped="):])
        elif line.startswith("zero_length="):
            rig["zero_length"] = line[len("zero_length="):] == "true"
        elif line.startswith("widget="):
            rig["widget"] = line[len("widget="):] == WIDGET_OBJECT_NAME
        elif line.startswith("bone="):
            f = _fields(line)
            rig["bones"].append(
                {
                    "name": _unescape(f["bone"]),
                    "parent": _opt_name(f["parent"]),
                    "connect": f["connect"] == "true",
                    "head": _parse_vec(f["head"]),
                    "tail": _parse_vec(f["tail"]),
                    "basis_z": _parse_vec(f["basis_z"]),
                    "control": f["control"] == "true",
                    "control_scale": float(f["control_scale"]),
                    "guide_id": _opt_name(f["guide_id"]),
                    "sibling_id": _opt_name(f["sibling_id"]),
                }
            )
        else:
            raise ValueError(f"unrecognised rig line: {line!r}")
    return rig


# ----------------------------------------------------------------------
# Vector helpers (the original utils, for the roll equation)
# ----------------------------------------------------------------------


def _project_direction(direction, normal):
    if direction.length_squared < EPSILON_SQ:
        return None
    projected = direction - normal * direction.dot(normal)
    if projected.length_squared < direction.length_squared * PARALLEL_SIN_SQ:
        return None
    projected.normalize()
    return projected


def _safe_perpendicular(direction):
    axes = sorted(
        (Vector((1, 0, 0)), Vector((0, 1, 0)), Vector((0, 0, 1))),
        key=lambda axis: abs(direction.dot(axis)),
    )
    for axis in axes:
        projected = _project_direction(axis, direction)
        if projected is not None:
            return projected
    return Vector((1, 0, 0))


def _set_roll_from_desired_z(bone, target):
    """The original's setBoneRollFromDesiredZ, verbatim in effect."""
    bone_y = bone.tail - bone.head
    if bone_y.length_squared < EPSILON_SQ:
        return
    bone_y.normalize()
    target = _project_direction(target, bone_y)
    if target is None:
        target = _safe_perpendicular(bone_y)
    bone.roll = 0.0
    zero_z = _project_direction(bone.z_axis.copy(), bone_y)
    if zero_z is None:
        zero_z = _safe_perpendicular(bone_y)
    cosine = max(-1.0, min(1.0, zero_z.dot(target)))
    sine = bone_y.dot(zero_z.cross(target))
    bone.roll = math.atan2(sine, cosine)


# ----------------------------------------------------------------------
# Widget (the original's three-circle control object)
# ----------------------------------------------------------------------


def _ensure_widget(armature_object):
    parent_collections = list(armature_object.users_collection)
    parent = parent_collections[0] if parent_collections else bpy.context.scene.collection
    collection = parent.children.get(WIDGET_COLLECTION_NAME)
    if collection is None:
        collection = bpy.data.collections.get(WIDGET_COLLECTION_NAME)
        if collection is None:
            collection = bpy.data.collections.new(WIDGET_COLLECTION_NAME)
        parent.children.link(collection)
    collection.hide_render = True
    collection.hide_viewport = True
    for obj in collection.objects:
        if bool(obj.get(WIDGET_PROPERTY, False)):
            return obj
    vertices = []
    edges = []
    for first_axis, second_axis in ((0, 1), (0, 2), (1, 2)):
        start = len(vertices)
        for index in range(CIRCLE_SEGMENTS):
            angle = (index / CIRCLE_SEGMENTS) * math.tau
            co = [0.0, 0.0, 0.0]
            co[first_axis] = math.cos(angle)
            co[second_axis] = math.sin(angle)
            vertices.append(tuple(co))
        for index in range(CIRCLE_SEGMENTS):
            edges.append((start + index, start + ((index + 1) % CIRCLE_SEGMENTS)))
    mesh = bpy.data.meshes.new(WIDGET_MESH_NAME)
    mesh.from_pydata(vertices, edges, [])
    mesh.update()
    obj = bpy.data.objects.new(WIDGET_OBJECT_NAME, mesh)
    obj[WIDGET_PROPERTY] = True
    collection.objects.link(obj)
    return obj


def _find_widget():
    for obj in bpy.data.objects:
        if obj.name == WIDGET_OBJECT_NAME and bool(obj.get(WIDGET_PROPERTY, False)):
            return obj
    return None


def parse_guide_snapshot(text):
    """The snapshot (bone=) lines of a boneguide-guide/1 document."""
    lines = text.splitlines()
    if not lines or lines[0] != "boneguide-guide/1":
        raise ValueError("expected boneguide-guide/1 header")
    armature = "Armature"
    bones = []
    for line in lines[1:]:
        if line.startswith("armature="):
            armature = _unescape(line[len("armature="):])
        elif line.startswith("bone="):
            f = _fields(line)
            bones.append(
                {
                    "name": _unescape(f["bone"]),
                    "parent": _opt_name(f["parent"]),
                    "connect": f["connect"] == "true",
                    "head": _parse_vec(f["head"]),
                    "tail": _parse_vec(f["tail"]),
                    "basis_z": _parse_vec(f["basis_z"]),
                    "guide_id": _opt_name(f["guide_id"]),
                    "sibling_id": _opt_name(f["sibling_id"]),
                    "custom_shape": f["custom_shape"],
                }
            )
    return armature, bones


def seed_from_guide(text):
    """Create the guide's snapshot bones in a fresh armature, so a
    rig that extends or re-orients existing bones applies against
    the scene state the guide describes. Returns the armature
    object, or None when the guide carries no snapshot."""
    armature_name, bones = parse_guide_snapshot(text)
    if not bones:
        return None
    obj = _get_or_create_armature(armature_name)
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    edit_bones = obj.data.edit_bones
    for spec in bones:
        bone = edit_bones.get(spec["name"])
        if bone is None:
            bone = edit_bones.new(spec["name"])
        bone.head = spec["head"]
        bone.tail = spec["tail"]
    for spec in bones:
        bone = edit_bones[spec["name"]]
        if spec["parent"] is None:
            bone.parent = None
            bone.use_connect = False
        else:
            bone.parent = edit_bones[spec["parent"]]
            bone.use_connect = spec["connect"]
        _set_id_prop(bone, ID_PROPERTY, spec["guide_id"])
        _set_id_prop(bone, SIBLING_ID_PROPERTY, spec["sibling_id"])
    for spec in bones:
        _set_roll_from_desired_z(edit_bones[spec["name"]], spec["basis_z"])
    obj.update_from_editmode()
    # Custom-shape markers: a seeded user shape is a plain stand-in
    # object (its identity is what matters — it is not the widget);
    # a seeded widget shape is the real control object.
    for spec in bones:
        if spec["custom_shape"] == "none":
            continue
        pose_bone = obj.pose.bones.get(spec["name"])
        if pose_bone is None:
            continue
        if spec["custom_shape"] == "widget":
            pose_bone.custom_shape = _ensure_widget(obj)
            pose_bone.use_custom_shape_bone_size = False
        else:
            marker = bpy.data.objects.get("SeededUserShape")
            if marker is None:
                marker = bpy.data.objects.new("SeededUserShape", None)
                bpy.context.scene.collection.objects.link(marker)
            pose_bone.custom_shape = marker
    bpy.ops.object.mode_set(mode="OBJECT")
    return obj


# ----------------------------------------------------------------------
# Apply / read back
# ----------------------------------------------------------------------


def _get_or_create_armature(name):
    obj = bpy.data.objects.get(name)
    if obj is not None and obj.type == "ARMATURE":
        return obj
    data = bpy.data.armatures.new(name)
    obj = bpy.data.objects.new(name, data)
    bpy.context.scene.collection.objects.link(obj)
    return obj


def _set_id_prop(bone, key, value):
    if value is None:
        if key in bone.keys():
            del bone[key]
    else:
        bone[key] = value


def apply_rig(text):
    """Apply one boneguide-rig/1 document to the scene. Returns the
    armature object."""
    rig = parse_rig(text)
    obj = _get_or_create_armature(rig["armature"])
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    edit_bones = obj.data.edit_bones

    # Create and position every bone first; parents afterwards, so a
    # rig may list a child before its parent.
    for spec in rig["bones"]:
        bone = edit_bones.get(spec["name"])
        if bone is None:
            bone = edit_bones.new(spec["name"])
        bone.head = spec["head"]
        bone.tail = spec["tail"]
    for spec in rig["bones"]:
        bone = edit_bones[spec["name"]]
        if spec["parent"] is None:
            bone.parent = None
            bone.use_connect = False
        else:
            bone.parent = edit_bones[spec["parent"]]
            bone.use_connect = spec["connect"]
        _set_id_prop(bone, ID_PROPERTY, spec["guide_id"])
        _set_id_prop(bone, SIBLING_ID_PROPERTY, spec["sibling_id"])
    for spec in rig["bones"]:
        _set_roll_from_desired_z(edit_bones[spec["name"]], spec["basis_z"])
    obj.update_from_editmode()

    # Provenance for byte-exact read-back: the build-result header
    # fields are scene state only through the consumer.
    obj.data["boneguide_skipped"] = rig.get("skipped", 0)
    obj.data["boneguide_zero_length"] = rig.get("zero_length", False)

    widget = _ensure_widget(obj) if rig.get("widget") else None
    if obj.pose is not None:
        for spec in rig["bones"]:
            pose_bone = obj.pose.bones.get(spec["name"])
            if pose_bone is None:
                continue
            pose_bone.rotation_mode = "XYZ"
            if spec["control"]:
                if widget is None:
                    widget = _ensure_widget(obj)
                pose_bone.custom_shape = widget
                pose_bone.use_custom_shape_bone_size = False
                scale = spec["control_scale"]
                pose_bone.custom_shape_scale_xyz = (scale, scale, scale)
            elif (
                pose_bone.custom_shape is not None
                and bool(pose_bone.custom_shape.get(WIDGET_PROPERTY, False))
            ):
                pose_bone.custom_shape = None
        if widget is not None and any(s["control"] for s in rig["bones"]):
            obj.data.show_bone_custom_shapes = True
    bpy.ops.object.mode_set(mode="OBJECT")
    return obj


def read_rig(armature_name, bone_names):
    """Re-read the named bones of an armature into boneguide-rig/1
    text, in the crate's canonical field order."""
    obj = bpy.data.objects[armature_name]
    widget = _find_widget()
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    edit_bones = obj.data.edit_bones
    lines = ["boneguide-rig/1"]
    lines.append(f"armature={_escape(obj.name)}")
    lines.append(f"skipped={int(obj.data.get('boneguide_skipped', 0))}")
    zero = bool(obj.data.get("boneguide_zero_length", False))
    lines.append(f"zero_length={'true' if zero else 'false'}")
    lines.append(f"widget={WIDGET_OBJECT_NAME if widget else 'none'}")
    pose = obj.pose
    for name in bone_names:
        bone = edit_bones[name]
        y = bone.tail - bone.head
        y = y.normalized() if y.length > 0 else Vector((0, 0, 0))
        control = False
        scale = 0.0
        if pose is not None:
            pose_bone = pose.bones.get(name)
            if (
                pose_bone is not None
                and widget is not None
                and pose_bone.custom_shape == widget
            ):
                control = True
                scale = float(pose_bone.custom_shape_scale_xyz[0])
        parent = bone.parent.name if bone.parent else "none"
        guide_id = bone.get(ID_PROPERTY)
        sibling_id = bone.get(SIBLING_ID_PROPERTY)
        lines.append(
            "bone={} parent={} connect={} head={} tail={} basis_x={} basis_y={} "
            "basis_z={} rotation_mode=XYZ control={} control_scale={} "
            "guide_id={} sibling_id={}".format(
                _escape(bone.name),
                _escape(parent) if parent != "none" else "none",
                "true" if bone.use_connect else "false",
                _fmt_vec(bone.head),
                _fmt_vec(bone.tail),
                _fmt_vec(bone.x_axis),
                _fmt_vec(y),
                _fmt_vec(bone.z_axis),
                "true" if control else "false",
                _fmt(scale),
                _escape(guide_id) if guide_id else "none",
                _escape(sibling_id) if sibling_id else "none",
            )
        )
    bpy.ops.object.mode_set(mode="OBJECT")
    return "\n".join(lines) + "\n"


def snapshot_guide(armature_name, mode, targets):
    """Export the live armature as a boneguide-guide/1 snapshot: every
    bone with its basis and persistent ids, plus the given targets.
    Guide authoring fields (points, axes, up) take the format's
    defaults; the crate's `detect` derives chain data from the
    snapshot, and a caller edits the guide fields from there."""
    obj = bpy.data.objects[armature_name]
    widget = _find_widget()
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    lines = ["boneguide-guide/1"]
    lines.append(f"armature={_escape(obj.name)}")
    lines.append(f"mode={mode}")
    lines.append("primary=+Y")
    lines.append("secondary=+Z")
    lines.append("bend=1.000000")
    lines.append("up=(0.000000,0.000000,1.000000)")
    lines.append("joint_end=none")
    lines.append("parent=none")
    lines.append("symmetry=none")
    lines.append("side_preset=SUFFIX_DOT_L_R")
    lines.append("add_controls=false")
    lines.append("points=0")
    lines.append("orientation=none")
    for target in targets:
        lines.append(f"target={_escape(target)}")
    pose = obj.pose
    for bone in obj.data.edit_bones:
        y = bone.tail - bone.head
        y = y.normalized() if y.length > 0 else Vector((0, 0, 0))
        shape = "none"
        if pose is not None:
            pose_bone = pose.bones.get(bone.name)
            if pose_bone is not None and pose_bone.custom_shape is not None:
                shape = (
                    "widget"
                    if bool(pose_bone.custom_shape.get(WIDGET_PROPERTY, False))
                    else "user"
                )
        parent = bone.parent.name if bone.parent else "none"
        guide_id = bone.get(ID_PROPERTY)
        sibling_id = bone.get(SIBLING_ID_PROPERTY)
        lines.append(
            "bone={} parent={} connect={} head={} tail={} basis_x={} basis_y={} "
            "basis_z={} guide_id={} sibling_id={} custom_shape={}".format(
                _escape(bone.name),
                _escape(parent) if parent != "none" else "none",
                "true" if bone.use_connect else "false",
                _fmt_vec(bone.head),
                _fmt_vec(bone.tail),
                _fmt_vec(bone.x_axis),
                _fmt_vec(y),
                _fmt_vec(bone.z_axis),
                _escape(guide_id) if guide_id else "none",
                _escape(sibling_id) if sibling_id else "none",
                shape,
            )
        )
    bpy.ops.object.mode_set(mode="OBJECT")
    return "\n".join(lines) + "\n"
