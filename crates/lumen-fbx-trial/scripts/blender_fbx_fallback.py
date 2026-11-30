# blender_fbx_fallback.py — the documented Blender-mediated
# fallback for the lumen-fbx production adapter.
#
# Invoked by the adapter ONLY for files the native route
# refuses by name (production record §3):
#   blender -b --factory-startup --python blender_fbx_fallback.py \
#       -- <in.fbx> <out.glb> <out-census.json>
#
# Imports the FBX with Blender's importer, writes a census
# JSON in the same shape as the trial's oracle census
# (counts the ingest record carries), and exports GLB.
# Blender version + exporter settings are recorded in the
# census, per the ingest plan's bench-route discipline.
import bpy
import json
import sys

argv = sys.argv[sys.argv.index("--") + 1:]
src, out_glb, out_json = argv[0], argv[1], argv[2]

bpy.ops.wm.read_factory_settings(use_empty=True)
res = {"file": src, "route": "blender-fallback",
       "blender_version": bpy.app.version_string}
try:
    bpy.ops.import_scene.fbx(filepath=src, use_anim=True)
except Exception as e:
    res["import_error"] = f"{type(e).__name__}: {e}"
    json.dump(res, open(out_json, "w"))
    sys.exit(0)

objs = list(bpy.data.objects)
res["objects"] = len(objs)
res["meshes"] = []
res["armatures"] = []
for ob in objs:
    if ob.type == "MESH":
        me = ob.data
        sk = 0
        if me.shape_keys:
            sk = len(me.shape_keys.key_blocks) - 1
        res["meshes"].append({"name": ob.name, "verts": len(me.vertices),
                              "polys": len(me.polygons), "shape_keys": sk,
                              "materials": len(me.materials)})
    elif ob.type == "ARMATURE":
        res["armatures"].append({"name": ob.name, "bones": len(ob.data.bones)})
res["materials"] = len(bpy.data.materials)
res["images"] = len(bpy.data.images)
res["cameras"] = sum(1 for o in objs if o.type == "CAMERA")
res["lights"] = sum(1 for o in objs if o.type == "LIGHT")
res["actions"] = [{"name": a.name, "range": list(a.frame_range)}
                  for a in bpy.data.actions]

bpy.ops.export_scene.gltf(filepath=out_glb, export_format="GLB",
                          export_yup=True)
res["exported"] = out_glb
json.dump(res, open(out_json, "w"))
