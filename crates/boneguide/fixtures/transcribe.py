#!/usr/bin/env python3
"""Transcribe the measured Bone Guide baselines into parity fixtures.

Run once (and re-run only when the measurement is re-taken):

    python3 fixtures/transcribe.py <dir-with-baseline-measure2-measure3-json>

Inputs are the study drivers' JSON dumps (baseline.json from
measure.py, measure2.json, measure3.json) — the original add-on's
own apply paths executed headless on the estate full build. Outputs,
checked in beside this script:

* `<case>.guide`    — the boneguide-guide/1 input for the case
* `<case>.expected` — the boneguide-rig/1 the original produced,
                       transcribed field-by-field from the dumps
* `<case>.rig`      — the crate's own output for the case (input to
                       the Blender consumer's round-trip verification)
* `bend.expected`, `mirror_minus_y.expected`, `expected_scenes.json`
"""

import json
import os
import subprocess
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
CRATE = os.path.dirname(HERE)
BIN = os.path.join(CRATE, "target", "debug", "boneguide")


def fmt(value):
    if value == 0.0:
        value = 0.0
    return repr(float(value))


def vec(v):
    return f"({fmt(v[0])},{fmt(v[1])},{fmt(v[2])})"


def opt_vec(v):
    return "none" if v is None else vec(v)


def esc(name):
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


def opt_name(name):
    return "none" if name is None else esc(name)


def bone_line_from_dump(bone, control=False, scale=0.0):
    return (
        f"bone={esc(bone['name'])} parent={opt_name(bone['parent'])} "
        f"connect={'true' if bone['use_connect'] else 'false'} "
        f"head={vec(bone['head'])} tail={vec(bone['tail'])} "
        f"basis_x={vec(bone['x_axis'])} basis_y={vec(bone['y_axis'])} "
        f"basis_z={vec(bone['z_axis'])} rotation_mode=XYZ "
        f"control={'true' if control else 'false'} control_scale={fmt(scale)} "
        f"guide_id={opt_name(bone['guide_id'])} sibling_id={opt_name(bone['sibling_id'])}"
    )


def snapshot_line(bone, custom_shape="none"):
    return (
        f"bone={esc(bone['name'])} parent={opt_name(bone['parent'])} "
        f"connect={'true' if bone['use_connect'] else 'false'} "
        f"head={vec(bone['head'])} tail={vec(bone['tail'])} "
        f"basis_x={vec(bone['x_axis'])} basis_y={vec(bone['y_axis'])} "
        f"basis_z={vec(bone['z_axis'])} "
        f"guide_id={opt_name(bone['guide_id'])} sibling_id={opt_name(bone['sibling_id'])} "
        f"custom_shape={custom_shape}"
    )


def guide_text(
    mode,
    primary,
    secondary,
    points,
    up=(0, 0, 1),
    bend=1.0,
    joint_end=None,
    parent=None,
    symmetry=None,
    side_preset="SUFFIX_DOT_L_R",
    add_controls=False,
    targets=(),
    snapshot=(),
):
    lines = ["boneguide-guide/1", "armature=Armature", f"mode={mode}"]
    lines.append(f"primary={primary}")
    lines.append(f"secondary={secondary}")
    lines.append(f"bend={fmt(bend)}")
    lines.append(f"up={vec(up)}")
    lines.append(f"joint_end={opt_vec(joint_end)}")
    lines.append(f"parent={opt_name(parent)}")
    lines.append(f"symmetry={symmetry if symmetry else 'none'}")
    lines.append(f"side_preset={side_preset}")
    lines.append(f"add_controls={'true' if add_controls else 'false'}")
    lines.append(f"points={len(points)}")
    for p in points:
        lines.append(f"p={vec(p)}")
    lines.append("orientation=none")
    for t in targets:
        lines.append(f"target={esc(t)}")
    lines.extend(snapshot)
    return "\n".join(lines) + "\n"


def rig_text(bones, skipped=0, zero_length=False, widget=False):
    lines = ["boneguide-rig/1", "armature=Armature", f"skipped={skipped}"]
    lines.append(f"zero_length={'true' if zero_length else 'false'}")
    lines.append(f"widget={'boneGuide_control' if widget else 'none'}")
    lines.extend(bones)
    return "\n".join(lines) + "\n"


def pose_control(pose, name):
    entry = pose.get(name)
    if not entry:
        return False, 0.0
    if entry["custom_shape"] == "boneGuide_control":
        return True, entry["custom_shape_scale_xyz"][0]
    return False, 0.0


CASES = {}


def case(name):
    def deco(fn):
        CASES[name] = fn
        return fn

    return deco


def main():
    src_dir = sys.argv[1]
    with open(os.path.join(src_dir, "baseline.json")) as fh:
        base = json.load(fh)["scenarios"]
    with open(os.path.join(src_dir, "measure2.json")) as fh:
        m2 = json.load(fh)["scenarios"]
    with open(os.path.join(src_dir, "measure3.json")) as fh:
        m3 = json.load(fh)["scenarios"]

    scenes = {}
    outputs = {}

    def emit(name, guide, expected, scene_bones=None):
        outputs[name] = (guide, expected)
        if scene_bones is not None:
            scenes[name] = scene_bones

    def expected_from_dump(scenario, names=None, pose=None, **kw):
        bones = scenario["bones"]
        if names is not None:
            by_name = {b["name"]: b for b in bones}
            bones = [by_name[n] for n in names]
        lines = []
        for b in bones:
            control, scale = pose_control(pose or {}, b["name"])
            lines.append(bone_line_from_dump(b, control, scale))
        return rig_text(lines, **kw)

    # ------------------------------------------------------------------
    # Create mode
    # ------------------------------------------------------------------
    pts_c1 = [(0, 0, 0), (0.3, 1, 0), (0.3, 2, 0), (0, 3, 0)]
    emit(
        "create_segment",
        guide_text("create", "+Y", "+Z", pts_c1),
        expected_from_dump(base["create_segment"]),
        base["create_segment"]["bones"],
    )
    pts_c2 = [(0, 0, 0), (1, 0.2, 0), (2, 0.2, 0.4)]
    emit(
        "create_joint",
        guide_text("create", "+X", "+Z", pts_c2),
        expected_from_dump(base["create_joint"]),
        base["create_joint"]["bones"],
    )
    emit(
        "create_joint_end",
        guide_text("create", "+X", "+Z", pts_c2, joint_end=(3, 0.2, 0.4)),
        expected_from_dump(base["create_joint_end"]),
        base["create_joint_end"]["bones"],
    )
    emit(
        "create_skip_zero",
        guide_text("create", "+Y", "+Z", [(0, 0, 0), (0, 1, 0), (0, 1, 0), (0, 2, 0)]),
        expected_from_dump(base["create_skip_zero"], skipped=1),
        base["create_skip_zero"]["bones"],
    )
    emit(
        "create_skip_tiny",
        guide_text(
            "create", "+Y", "+Z",
            [(0, 0, 0), (0, 1, 0), (0, 1.000001, 0), (0, 2, 0)],
        ),
        expected_from_dump(base["create_skip_tiny"], skipped=1),
        base["create_skip_tiny"]["bones"],
    )
    emit(
        "create_all_zero",
        guide_text("create", "+Y", "+Z", [(1, 1, 1), (1, 1, 1), (1, 1, 1)]),
        expected_from_dump(base["create_all_zero"], skipped=2),
        [],
    )
    emit(
        "create_joint_end_skip",
        guide_text("create", "+X", "+Z", pts_c2, joint_end=(2.0000001, 0.2, 0.4)),
        expected_from_dump(
            m2["create_joint_end_skip"],
            skipped=m2["create_joint_end_skip"]["result"]["skipped"],
        ),
        m2["create_joint_end_skip"]["bones"],
    )

    # Extend mode: the Parent bone is untouched by generation, so its
    # snapshot comes straight out of the scenario dump.
    for case_name, start in (
        ("extend_connect", (0, 0, 0)),
        ("extend_offset", (0.05, 0, 0)),
    ):
        sc = base[case_name]
        parent_dump = next(b for b in sc["bones"] if b["name"] == "Parent")
        created = sc["result"]["created_bones"]
        pts = [start, (start[0], 1, 0), (start[0], 2, 0)]
        emit(
            case_name,
            guide_text(
                "create", "+Y", "+Z", pts, parent="Parent",
                snapshot=[snapshot_line(parent_dump)],
            ),
            expected_from_dump(sc, names=created),
            [b for b in sc["bones"] if b["name"] in created],
        )

    # Add Controls on create. The scenario measured the pose state
    # (assignment + scale) over the identical create as create_segment;
    # assignment does not move bones, so the geometry is that case's.
    sc = base["controls_assign"]
    seg_bones = base["create_segment"]["bones"]
    emit(
        "controls_assign",
        guide_text("create", "+Y", "+Z", pts_c1, add_controls=True),
        expected_from_dump(
            {"bones": seg_bones}, pose=sc["pose"], widget=True
        ),
        seg_bones,
    )

    # ------------------------------------------------------------------
    # Symmetry creates
    # ------------------------------------------------------------------
    pts_s1 = [(0.5, 0, 0), (0.8, 1, 0), (0.8, 2, 0), (0.5, 3, 0)]
    emit(
        "symmetry_x_create",
        guide_text("create", "+Y", "+Z", pts_s1, symmetry="X"),
        expected_from_dump(base["symmetry_x_create"]),
        base["symmetry_x_create"]["bones"],
    )
    emit(
        "symmetry_x_prefix_preset",
        guide_text(
            "create", "+Y", "+Z", pts_s1, symmetry="X",
            side_preset="PREFIX_L_R",
        ),
        expected_from_dump(base["symmetry_x_prefix_preset"]),
        base["symmetry_x_prefix_preset"]["bones"],
    )
    emit(
        "symmetry_y_preserve_side",
        guide_text(
            "create", "+Y", "+Z",
            [(0, 0.5, 0), (0, 0.8, 1), (0, 0.8, 2), (0, 0.5, 3)],
            up=(1, 0, 0), symmetry="Y",
        ),
        expected_from_dump(base["symmetry_y_preserve_side"]),
        base["symmetry_y_preserve_side"]["bones"],
    )
    emit(
        "symmetry_joint_mirror",
        guide_text(
            "create", "+X", "+Z",
            [(0.5, 0, 0), (1.5, 0.2, 0), (2.5, 0.2, 0.4)],
            symmetry="X",
        ),
        expected_from_dump(base["symmetry_joint_mirror"]),
        base["symmetry_joint_mirror"]["bones"],
    )
    for case_name, pre_key in (
        ("symmetry_x_extend_shared_parent", "pre_symmetry_extend_shared"),
        ("symmetry_x_extend_named_parent", "pre_symmetry_extend_named"),
    ):
        sc = m2[case_name]
        pre = m3[pre_key]["bones"]
        parent = pre[0]["name"] if case_name.endswith("shared_parent") else "Arm.L"
        emit(
            case_name,
            guide_text(
                "create", "+Y", "+Z",
                [(0.5, 0, 0), (0.8, 1, 0), (0.5, 2, 0)],
                parent=parent, symmetry="X",
                snapshot=[snapshot_line(b) for b in pre],
            ),
            expected_from_dump(
                sc, names=sc["source_names"] + sc["sibling_names"]
            ),
            [
                b for b in sc["bones"]
                if b["name"] in sc["source_names"] + sc["sibling_names"]
            ],
        )

    # ------------------------------------------------------------------
    # Re-orient mode
    # ------------------------------------------------------------------
    pre_seg = m3["pre_reorient_segment"]
    seg_names = pre_seg["result"]["created_bones"]
    seg_snapshot = [snapshot_line(b) for b in pre_seg["bones"]]
    new_pts = [(0, 0, 0), (0.2, 1, 0), (0.2, 2, 0), (0, 3.5, 0)]
    emit(
        "reorient_segment",
        guide_text(
            "orient", "+Y", "+Z", new_pts,
            targets=seg_names, snapshot=seg_snapshot,
        ),
        expected_from_dump(base["reorient_segment"], names=seg_names),
        [b for b in base["reorient_segment"]["bones"] if b["name"] in seg_names],
    )
    emit(
        "reorient_zero_blocked",
        guide_text(
            "orient", "+Y", "+Z", [(0, 0, 0), (0, 1, 0), (0, 1, 0)],
            targets=seg_names[:2], snapshot=seg_snapshot,
        ),
        expected_from_dump(
            base["reorient_zero_blocked"], names=seg_names[:2], zero_length=True
        ),
        [b for b in base["reorient_zero_blocked"]["bones"] if b["name"] in seg_names[:2]],
    )
    pre_joint = m3["pre_reorient_joint"]
    joint_names = pre_joint["result"]["created_bones"]
    emit(
        "reorient_joint",
        guide_text(
            "orient", "+X", "+Z",
            [(0, 0, 0.5), (1, 0.2, 0.5), (2, 0.6, 0.5)],
            joint_end=(3, 0.6, 0.5),
            targets=joint_names,
            snapshot=[snapshot_line(b) for b in pre_joint["bones"]],
        ),
        expected_from_dump(base["reorient_joint"], names=joint_names),
        [b for b in base["reorient_joint"]["bones"] if b["name"] in joint_names],
    )
    # The projected non-planar chain (measure2's init-driven values).
    proj = m2["reorient_detect_project"]
    pre_proj = m3["pre_detect_project"]["bones"]
    emit(
        "reorient_detect_project",
        guide_text(
            "orient",
            proj["primary_after_init"],
            proj["secondary_after_init"],
            [tuple(p) for p in proj["projected_points"]],
            up=tuple(proj["plane_normal"]),
            targets=["B1", "B2", "B3"],
            snapshot=[snapshot_line(b) for b in pre_proj],
        ),
        expected_from_dump(proj, names=["B1", "B2", "B3"]),
        [b for b in proj["bones"] if b["name"] in ("B1", "B2", "B3")],
    )
    # First-bone parent snap.
    snap = m2["reorient_first_bone_parent_snap"]
    pre_snap = m3["pre_snap_probe"]["bones"]
    emit(
        "reorient_first_bone_parent_snap",
        guide_text(
            "orient", "+Y", "+Z",
            [(0.00005, 0, 0), (0.2, 1, 0), (0.2, 2, 0)],
            targets=["A", "B"],
            snapshot=[snapshot_line(b) for b in pre_snap],
        ),
        expected_from_dump(snap, names=["A", "B"]),
        [b for b in snap["bones"] if b["name"] in ("A", "B")],
    )
    # Orient + controls with a preserved user shape.
    oc = m2["orient_controls"]
    oc_names = [b["name"] for b in oc["before"]["bones"]]
    oc_snapshot = []
    for b in oc["before"]["bones"]:
        shape = "none"
        final_shape = oc["pose"][b["name"]]["custom_shape"]
        if final_shape not in (None, "boneGuide_control"):
            shape = "user"
        oc_snapshot.append(snapshot_line(b, custom_shape=shape))
    emit(
        "orient_controls",
        guide_text(
            "orient", "+Y", "+Z", pts_c1,
            targets=oc_names, snapshot=oc_snapshot, add_controls=True,
        ),
        expected_from_dump(oc, names=oc_names, pose=oc["pose"], widget=True),
        oc["bones"],
    )

    # ------------------------------------------------------------------
    # Detection fixtures
    # ------------------------------------------------------------------
    detect = m3["detect_full"]
    for key, sc in detect.items():
        name = f"detect_{key}"
        guide = guide_text(
            "detect", "+Y", "+Z", [],
            targets=sc["boneNames"],
            snapshot=[snapshot_line(b) for b in sc["bones"]],
        )
        lines = ["boneguide-detect/1"]
        lines.append(f"primary={sc['primaryAxis']}")
        lines.append(f"secondary={sc['secondaryAxis']}")
        lines.append(f"points={len(sc['guidePoints'])}")
        for p in sc["guidePoints"]:
            lines.append(f"p={vec(p)}")
        lines.append(f"up={vec(sc['upVector'])}")
        lines.append(f"chain_end={vec(sc['chainEndPoint'])}")
        center = sc["centerIndex"]
        lines.append(f"center={'none' if center is None else center}")
        lines.append(f"orientation={opt_vec(sc['orientationPoint'])}")
        lines.append("bones=" + ",".join(sc["boneNames"]))
        outputs[name] = (guide, "\n".join(lines) + "\n")

    # ------------------------------------------------------------------
    # Bend + mirror unit fixtures
    # ------------------------------------------------------------------
    bend = base["bend_values"]
    ref = [(0, 0, 0), (0.5, 1, 0), (0.5, 2, 0), (0, 3, 0)]
    lines = [f"points={len(ref)}"]
    for p in ref:
        lines.append(f"r={vec(p)}")
    for value in ("0.0", "0.22", "0.5", "1.0"):
        lines.append(f"bend={fmt(float(value))}")
        for p in bend[value]["points"]:
            lines.append(f"p={vec(p)}")
    with open(os.path.join(HERE, "bend.expected"), "w") as fh:
        fh.write("\n".join(lines) + "\n")

    mir = base["symmetry_minus_y_mirror"]
    lines = ["points=4"]
    for p in [(0.5, 3, 0), (0.8, 2, 0), (0.8, 1, 0), (0.5, 0, 0)]:
        lines.append(f"p={vec(p)}")
    lines.append("up=(0.000000,0.000000,1.000000)")
    lines.append("primary=-Y")
    lines.append("secondary=+Z")
    lines.append("axis=X")
    lines.append(f"sibling_points={len(mir['points'])}")
    for p in mir["points"]:
        lines.append(f"s={vec(p)}")
    lines.append(f"sibling_up={vec(mir['up'])}")
    lines.append(f"sibling_primary={mir['primary']}")
    lines.append(f"sibling_secondary={mir['secondary']}")
    lines.append(f"sibling_joint_end={opt_vec(mir['joint_end'])}")
    with open(os.path.join(HERE, "mirror_minus_y.expected"), "w") as fh:
        fh.write("\n".join(lines) + "\n")

    # ------------------------------------------------------------------
    # Write guides + expectations; run the crate for consumer rigs.
    # ------------------------------------------------------------------
    for name, (guide, expected) in sorted(outputs.items()):
        with open(os.path.join(HERE, f"{name}.guide"), "w") as fh:
            fh.write(guide)
        ext = "expected-detect" if name.startswith("detect_") else "expected"
        with open(os.path.join(HERE, f"{name}.{ext}"), "w") as fh:
            fh.write(expected)
        if ext == "expected":
            proc = subprocess.run(
                [BIN, "build", os.path.join(HERE, f"{name}.guide")],
                capture_output=True, text=True,
            )
            if proc.returncode != 0:
                print(f"CRATE REFUSED {name}: {proc.stderr.strip()}")
                continue
            with open(os.path.join(HERE, f"{name}.rig"), "w") as fh:
                fh.write(proc.stdout)

    with open(os.path.join(HERE, "expected_scenes.json"), "w") as fh:
        json.dump(scenes, fh, indent=1, sort_keys=True)
    print(f"transcribed {len(outputs)} cases, {len(scenes)} scene expectations")


if __name__ == "__main__":
    main()
