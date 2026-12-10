"""Consumer verification: for every rig fixture, seed the scene
from its guide's snapshot (the bones the guide describes as already
present), apply the rig with the consumer, re-read it, and compare;
then compare the applied scene against the original add-on's
measured baseline for the cases that have one.

Round-trip comparison is two-tier: byte-identity is reported per
case, and semantic identity — every discrete field exact, float
fields within 1.5e-6 — is required. The gap between the tiers is
Blender's float32 rest-pose storage: a bone basis reconstructed
from a float32 roll can land one unit in the sixth decimal away
from the float64 spec value (the original's own measured bases
carry the same wobble).

Usage (estate full build, headless):
    blender -b -noaudio --factory-startup -Y \
        --python verify_roundtrip.py -- <fixtures-dir> <report.json>

Scene expectations come from the fixtures' expected_scenes.json
(the original's measured bone dumps, per case).
"""

import json
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))

import bpy  # noqa: E402

import boneguide_consumer as consumer  # noqa: E402

TOL = 1e-6


def reset():
    bpy.ops.wm.read_factory_settings(use_empty=True)


def bone_names_of(rig_text):
    names = []
    for line in rig_text.splitlines():
        if line.startswith("bone="):
            body = line[len("bone="):]
            names.append(consumer._unescape(body.split(" ")[0]))
    return names


def id_tokens(bones):
    """Map each distinct id to a token by first appearance, so the
    cross-reference structure compares exactly while values (random
    in the original, deterministic in the port) are abstracted."""
    tokens = {}
    out = []
    for bone in bones:
        row = dict(bone)
        for key in ("guide_id", "sibling_id"):
            value = row.get(key)
            if value:
                if value not in tokens:
                    tokens[value] = f"ID{len(tokens)}"
                row[key] = tokens[value]
            else:
                row[key] = None
        out.append(row)
    return out


def close(a, b):
    return all(abs(x - y) <= TOL for x, y in zip(a, b))


def compare_scene(case, baseline_bones, scene_bones):
    """scene_bones: consumer-format dicts dumped from the live scene."""
    problems = []
    if len(baseline_bones) != len(scene_bones):
        return [f"bone count {len(scene_bones)} != baseline {len(baseline_bones)}"]
    base = id_tokens(baseline_bones)
    scene = id_tokens(scene_bones)
    for bb, sb in zip(base, scene):
        if bb["name"] != sb["name"]:
            problems.append(f"name {sb['name']} != {bb['name']}")
            continue
        if bb["parent"] != sb["parent"]:
            problems.append(f"{bb['name']}: parent {sb['parent']} != {bb['parent']}")
        if bool(bb["use_connect"]) != bool(sb["use_connect"]):
            problems.append(f"{bb['name']}: connect differs")
        for field in ("head", "tail", "x_axis", "y_axis", "z_axis"):
            if not close(bb[field], sb[field]):
                problems.append(
                    f"{bb['name']}: {field} {sb[field]} != baseline {bb[field]}"
                )
        if bb["guide_id"] != sb["guide_id"] or bb["sibling_id"] != sb["sibling_id"]:
            problems.append(f"{bb['name']}: id cross-reference structure differs")
    return problems


def dump_scene_bones(armature_name, names):
    obj = bpy.data.objects[armature_name]
    bpy.context.view_layer.objects.active = obj
    obj.select_set(True)
    bpy.ops.object.mode_set(mode="EDIT")
    out = []
    for name in names:
        bone = obj.data.edit_bones[name]
        y = bone.tail - bone.head
        y = y.normalized() if y.length > 0 else y
        out.append(
            {
                "name": bone.name,
                "head": [bone.head.x, bone.head.y, bone.head.z],
                "tail": [bone.tail.x, bone.tail.y, bone.tail.z],
                "x_axis": [bone.x_axis.x, bone.x_axis.y, bone.x_axis.z],
                "y_axis": [y.x, y.y, y.z],
                "z_axis": [bone.z_axis.x, bone.z_axis.y, bone.z_axis.z],
                "parent": bone.parent.name if bone.parent else None,
                "use_connect": bool(bone.use_connect),
                "guide_id": bone.get("bone_guide_id"),
                "sibling_id": bone.get("bone_guide_id_sibling"),
            }
        )
    bpy.ops.object.mode_set(mode="OBJECT")
    return out


FLOAT_FIELDS = {"head", "tail", "basis_x", "basis_y", "basis_z", "control_scale"}
ROUNDTRIP_TOL = 1.5e-6


def _parse_fields(line):
    fields = {}
    for part in line.split(" "):
        key, _, value = part.partition("=")
        fields[key] = value
    return fields


def _floats_of(value):
    if value.startswith("("):
        return [float(p) for p in value[1:-1].split(",")]
    return [float(value)]


def compare_rig_texts(expected, actual):
    """Field-aware rig comparison: discrete fields exact, float
    fields within ROUNDTRIP_TOL. Returns (problems, max_dev)."""
    problems = []
    max_dev = 0.0
    exp_lines = expected.splitlines()
    act_lines = actual.splitlines()
    if len(exp_lines) != len(act_lines):
        return [f"line count {len(act_lines)} != {len(exp_lines)}"], max_dev
    for exp, act in zip(exp_lines, act_lines):
        if exp == act:
            continue
        if not exp.startswith("bone="):
            problems.append(f"header differs: {act!r} != {exp!r}")
            continue
        ef, af = _parse_fields(exp), _parse_fields(act)
        if set(ef) != set(af):
            problems.append(f"field set differs on {ef.get('bone')}")
            continue
        for key in ef:
            if ef[key] == af[key]:
                continue
            if key in FLOAT_FIELDS:
                for x, y in zip(_floats_of(ef[key]), _floats_of(af[key])):
                    dev = abs(x - y)
                    max_dev = max(max_dev, dev)
                    if dev > ROUNDTRIP_TOL:
                        problems.append(
                            f"{ef['bone']}: {key} deviates {dev:.2e}"
                        )
            else:
                problems.append(
                    f"{ef['bone']}: {key} {af[key]!r} != {ef[key]!r}"
                )
    return problems, max_dev


def main():
    argv = sys.argv[sys.argv.index("--") + 1:]
    fixtures_dir, report_path = argv
    with open(os.path.join(fixtures_dir, "expected_scenes.json")) as fh:
        expected_scenes = json.load(fh)
    report = {"roundtrip": {}, "scene_parity": {}}

    rig_files = sorted(
        f for f in os.listdir(fixtures_dir) if f.endswith(".rig")
    )
    for rig_file in rig_files:
        case = rig_file[: -len(".rig")]
        with open(os.path.join(fixtures_dir, rig_file)) as fh:
            rig_text = fh.read()
        reset()
        try:
            guide_path = os.path.join(fixtures_dir, f"{case}.guide")
            if os.path.exists(guide_path):
                with open(guide_path) as fh:
                    consumer.seed_from_guide(fh.read())
            consumer.apply_rig(rig_text)
            names = bone_names_of(rig_text)
            armature = "Armature"
            readback = consumer.read_rig(armature, names)
            problems, max_dev = compare_rig_texts(rig_text, readback)
            report["roundtrip"][case] = {
                "byte_identical": readback == rig_text,
                "identical": not problems,
                "max_float_dev": max_dev,
                "problems": problems,
                "diff": None if readback == rig_text else {
                    "expected": rig_text,
                    "actual": readback,
                },
            }
            # Scene parity against the original's measured baseline.
            expected_bones = expected_scenes.get(case)
            if expected_bones is not None:
                scene_bones = dump_scene_bones(armature, names)
                problems = compare_scene(case, expected_bones, scene_bones)
                report["scene_parity"][case] = {"problems": problems}
        except Exception as exc:  # noqa: BLE001
            import traceback

            report["roundtrip"][case] = {
                "byte_identical": False,
                "identical": False,
                "problems": [f"{type(exc).__name__}: {exc}"],
                "diff": f"{type(exc).__name__}: {exc}",
                "traceback": traceback.format_exc(),
            }
    with open(report_path, "w") as fh:
        json.dump(report, fh, indent=1, sort_keys=True)
    failed = [k for k, v in report["roundtrip"].items() if not v["identical"]]
    failed += [
        k for k, v in report["scene_parity"].items() if v["problems"]
    ]
    print("ROUNDTRIP DONE", "FAILURES:", failed if failed else "none")


main()
