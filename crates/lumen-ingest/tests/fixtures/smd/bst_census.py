"""Blender Source Tools import census for one SMD file.

Runs headless under the pinned official Blender build with
the BST addon enabled from a lane-local user-scripts dir.
Dumps, as JSON: the import operator result, the armature's
rest bone heads/tails/lengths (the scale probe), and for
every scene frame every pose bone's matrix_basis quaternion
and translation (the local transform BST derived from the
SMD). The Rust gate battery compares basis-invariant
quantities (per-frame relative rotation angles, translation
delta norms) between this dump and the native reader.
"""
import addon_utils
import bpy
import json
import sys

argv = sys.argv[sys.argv.index("--") + 1:]
smd_path, out_path = argv[0], argv[1]

bpy.ops.wm.read_factory_settings(use_empty=True)
loaded_default, loaded_now = addon_utils.check("io_scene_valvesource")
print("BST check:", loaded_default, loaded_now)
addon_utils.enable("io_scene_valvesource", default_set=False, persistent=False)
loaded_default, loaded_now = addon_utils.check("io_scene_valvesource")
print("BST enabled:", loaded_default, loaded_now)

bpy.context.scene.render.fps = 30
result = bpy.ops.import_scene.smd(filepath=smd_path)
print("IMPORT RESULT", result)

dump = {"operator_result": sorted(result), "smd": smd_path}
armatures = [ob for ob in bpy.context.scene.objects if ob.type == "ARMATURE"]
dump["objects"] = [(ob.name, ob.type) for ob in bpy.context.scene.objects]
if armatures:
    arm = armatures[0]
    dump["armature"] = arm.name
    dump["rest"] = {
        b.name: {
            "head": list(b.head_local),
            "tail": list(b.tail_local),
            "length": b.length,
        }
        for b in arm.data.bones
    }
    fstart = bpy.context.scene.frame_start
    fend = bpy.context.scene.frame_end
    dump["frame_start"] = fstart
    dump["frame_end"] = fend
    frames = {}
    for frame in range(fstart, fend + 1):
        bpy.context.scene.frame_set(frame)
        frames[str(frame)] = {
            pb.name: {
                "quat": list(pb.matrix_basis.to_quaternion()),
                "loc": list(pb.matrix_basis.to_translation()),
            }
            for pb in arm.pose.bones
        }
    dump["frames"] = frames

with open(out_path, "w") as fh:
    json.dump(dump, fh, indent=1)
print("DUMPED", out_path)
