#!/usr/bin/env python3
"""The GeoFunc parts runner (DESIGN section 10.2): the Blender-side
entry of the bridge's parts mode, an estate sibling of the package's
own geofunc_run.py.

It drives the runtime's worker machinery (tools/exec_worker.py)
unchanged — same reset, same entry logic, same fused export — through
an Ext subclass that, after the stock fused export of the same build,
decomposes the result from the runtime's own provenance records
(geofunc_rt.mc): the last assembly record of the build is the root
assembly, the last weld record a welded root. Members are realised
with the runtime's own to_mesh_object and written as a parts GLB in
the layout the publisher's glbtool.write_glb defines for named parts
(root node carrying the de-quantisation transform, one named child
node per part, KHR_mesh_quantization, 16-bit positions, vertices
welded by quantisation equality, degenerate triangles dropped).

What the runner cannot decompose it says so in parts.json (written
beside the parts GLB): the host census is the structure authority for
boolean and single-part programmes, and the host verifies the two
derivations against each other — a disagreement fails the run there,
never here silently.

The seed discipline is the package runner's: the literal seed is read
from the program file's `# geofunc-seed:` line, applied after the
reset, and stamped into the status record; a file without one is
refused.
"""

import json
import os
import re
import struct
import sys

SEED_LINE = re.compile(r"^# geofunc-seed: (\d+)\s*$", re.M)
PROFILE = "gf-1"
NAMESPACES = ("strict", "permissive")
ADDON = "add_curve_extra_objects"


class GeofuncSeedMissing(Exception):
    pass


def soup_of(obj):
    """The evaluated triangle soup of one Blender object, in world
    space, converted to the glTF frame (x, z, -y) the fused exporter
    writes."""
    import bpy
    import numpy as np

    dg = bpy.context.evaluated_depsgraph_get()
    ev = obj.evaluated_get(dg)
    mesh = ev.to_mesh()
    try:
        mesh.calc_loop_triangles()
        mw = np.array(ev.matrix_world, dtype=np.float64)
        vs = np.empty(len(mesh.vertices) * 3, dtype=np.float64)
        mesh.vertices.foreach_get("co", vs)
        vs = vs.reshape(-1, 3) @ mw[:3, :3].T + mw[:3, 3]
        fs = np.empty(len(mesh.loop_triangles) * 3, dtype=np.int64)
        mesh.loop_triangles.foreach_get("vertices", fs)
        fs = fs.reshape(-1, 3)
    finally:
        ev.to_mesh_clear()
    # Blender (x, y, z) -> glTF (x, z, -y).
    return np.stack([vs[:, 0], vs[:, 2], -vs[:, 1]], axis=1), fs


def merged_soup(objects):
    import numpy as np

    vs_all, fs_all, off = [], [], 0
    for o in objects:
        if o is None or o.type != "MESH":
            continue
        v, f = soup_of(o)
        if len(f):
            vs_all.append(v)
            fs_all.append(f + off)
            off += len(v)
    if not vs_all:
        return np.zeros((0, 3)), np.zeros((0, 3), dtype=np.int64)
    return np.concatenate(vs_all), np.concatenate(fs_all)


def _pad(b, fill=b"\x00"):
    return b + fill * ((4 - len(b) % 4) % 4)


def write_glb(nodes, generator="geofunc parts export (glbtool layout)"):
    """The publisher's named-parts GLB layout (cas_demo/glbtool.py's
    write_glb, DESIGN section 10.2): positions quantised to 16 bits
    over the file's bounding box under a root node carrying the
    de-quantisation transform; vertices welded by quantisation
    equality per node; degenerate triangles dropped; indices 16 or 32
    bits; no normals, no materials."""
    import numpy as np

    nodes = [(n, np.asarray(v, np.float64), np.asarray(f, np.int64)) for n, v, f in nodes if len(f)]
    if not nodes:
        raise ValueError("no geometry")
    allv = np.concatenate([v for _, v, _ in nodes])
    lo, hi = allv.min(0), allv.max(0)
    span = np.where(hi - lo > 1e-12, hi - lo, 1.0)
    gl = {"asset": {"version": "2.0", "generator": generator},
          "extensionsUsed": ["KHR_mesh_quantization"],
          "extensionsRequired": ["KHR_mesh_quantization"],
          "scene": 0, "scenes": [{"nodes": [0]}],
          "nodes": [{"name": "root", "translation": lo.tolist(), "scale": span.tolist(),
                     "children": []}],
          "meshes": [], "accessors": [], "bufferViews": [], "buffers": [{}]}
    blob = bytearray()
    dropped = {}
    for name, v, f in nodes:
        n_in = len(f)
        q = np.rint((v - lo) / span * 65535.0).clip(0, 65535).astype(np.uint16)
        uq, inv = np.unique(q, axis=0, return_inverse=True)
        f = inv.reshape(-1)[f]
        f = f[(f[:, 0] != f[:, 1]) & (f[:, 1] != f[:, 2]) & (f[:, 0] != f[:, 2])]
        dropped[name] = int(n_in - len(f))
        if not len(f):
            continue
        used, f = np.unique(f, return_inverse=True)
        uq, f = uq[used], f.reshape(-1, 3)
        idx_t, idx_ct = ("<u2", 5123) if len(uq) <= 65535 else ("<u4", 5125)
        for data, target in ((uq.astype("<u2").tobytes(), 34962), (f.astype(idx_t).tobytes(), 34963)):
            gl["bufferViews"].append({"buffer": 0, "byteOffset": len(blob),
                                      "byteLength": len(data), "target": target})
            blob += _pad(data)
        b = len(gl["bufferViews"])
        gl["accessors"].append({"bufferView": b - 2, "componentType": 5123, "normalized": True,
                                "count": int(len(uq)), "type": "VEC3",
                                "min": uq.min(0).tolist(), "max": uq.max(0).tolist()})
        gl["accessors"].append({"bufferView": b - 1, "componentType": idx_ct,
                                "count": int(f.size), "type": "SCALAR"})
        a = len(gl["accessors"])
        gl["meshes"].append({"name": name, "primitives": [{"attributes": {"POSITION": a - 2},
                                                           "indices": a - 1, "mode": 4}]})
        gl["nodes"].append({"name": name, "mesh": len(gl["meshes"]) - 1})
        gl["nodes"][0]["children"].append(len(gl["nodes"]) - 1)
    gl["buffers"][0]["byteLength"] = len(blob)
    js = _pad(json.dumps(gl, separators=(",", ":")).encode(), b" ")
    out = struct.pack("<4sII", b"glTF", 2, 12 + 8 + len(js) + 8 + len(blob))
    out += struct.pack("<II", len(js), 0x4E4F534A) + js
    out += struct.pack("<II", len(blob), 0x004E4942) + bytes(blob)
    return out, dropped


def join_members(rec):
    """The member values of a weld (`join`) provenance record: the
    record embeds either the operand's assembly record or its member
    list directly."""
    inner = rec[1]
    if isinstance(inner, tuple) and len(inner) == 2 and inner[0] == "asm":
        return list(inner[1])
    return list(inner)


def make_ext(EW):
    class PartsExt(EW.Ext):
        """The package runner's PkgExt behaviour (seed from the program
        file, applied after reset, stamped in the record) plus the
        parts decomposition after the stock fused export."""

        cur = None
        seed = None
        ns = None

        def start(self, item):
            super().start(item)
            self.cur = item
            self.seed = None
            self.ns = None
            try:
                with open(item["code"]) as f:
                    m = SEED_LINE.findall(f.read())
            except OSError:
                m = []
            if m:
                self.seed = int(m[-1])

        def after_reset(self, flavour):
            super().after_reset(flavour)
            if self.seed is not None:
                from geofunc_rt import rt_base
                rt_base.seed_program(self.seed)

        def run(self, path):
            if self.seed is None:
                raise GeofuncSeedMissing(
                    f"{os.path.basename(str(self.cur.get('code')))}: no '# geofunc-seed: <int>' "
                    "line (geofunc's launcher writes it)")
            self.ns = super().run(path)
            return self.ns

        def record(self, rec):
            rec = super().record(rec)
            if "ok" in rec:
                rec["seed_literal"] = self.seed
            return rec

        # --------------------------------------------------------------
        def _decompose(self):
            """(root_shape, members) from the runtime's provenance: the
            last assembly record of the build is the root assembly; the
            last weld record, when later, is a welded root."""
            from geofunc_rt import mc

            root = None
            for _gid, (_g, rec) in list(mc._PROV.items()):
                if not (isinstance(rec, tuple) and rec):
                    continue
                if rec[0] == "asm":
                    root = ("assembly", list(rec[1]))
                elif rec[0] == "join":
                    root = ("weld-assembly", join_members(rec))
            if root is None:
                return "single", None
            return root

        def _realise(self, value):
            """The Blender objects one graph value realises to (the
            object and its mesh children), or the value itself when it
            already is an object."""
            import bpy

            if isinstance(value, bpy.types.Object):
                objs = [value] + list(value.children_recursive)
                return [o for o in objs if o.type == "MESH"]
            from geofunc_rt._core.nodes.execute.execute import to_mesh_object

            mo = to_mesh_object(value)
            obj = mo.item() if hasattr(mo, "item") else mo
            if obj is None:
                return []
            objs = [obj] + list(obj.children_recursive)
            return [o for o in objs if o.type == "MESH"]

        def export(self, meshes, item):
            # The fused export first, byte-for-byte the stock behaviour:
            # it is the determinism gate's artefact, from this same build.
            EW.gltf_export(meshes, item["glb"])
            names = list(item.get("parts_names") or [])
            shape, members = self._decompose()
            fused_v, fused_f = merged_soup(meshes)
            report = {
                "root_shape": shape,
                "runtime_members": None,
                "member_faces_extracted": [],
                "member_degenerate_dropped": [],
                "result_degenerate_dropped": 0,
                "result_faces_extracted": int(len(fused_f)),
                "multi_result": False,
                "notes": [],
            }
            if self.ns is not None:
                others = [k for k in self.ns
                          if k.endswith("_result") and k != "asset_result"]
                if others:
                    report["multi_result"] = True
                    report["notes"].append(
                        "programme carries additional *_result values "
                        + ", ".join(sorted(others))
                        + "; the decomposition covers the geometry() entry only")
            nodes = []
            if shape in ("assembly", "weld-assembly") and members is not None:
                report["runtime_members"] = len(members)
                if shape == "assembly":
                    for i, m in enumerate(members):
                        v, f = merged_soup(self._realise(m))
                        report["member_faces_extracted"].append(int(len(f)))
                        name = names[i] if i < len(names) else f"part_{i + 1:02}"
                        nodes.append((name, v, f))
                else:
                    # Welded root: the members merged into the whole;
                    # the one node is the fused realisation itself.
                    name = names[0] if names else "result"
                    nodes.append((name, fused_v, fused_f))
            else:
                name = names[0] if names else "result"
                nodes.append((name, fused_v, fused_f))
            data, dropped = write_glb(nodes)
            if shape == "assembly":
                report["member_degenerate_dropped"] = [
                    int(dropped.get(name, 0)) for name, _v, _f in nodes
                ]
                report["result_degenerate_dropped"] = 0
            else:
                report["member_degenerate_dropped"] = []
                report["result_degenerate_dropped"] = int(
                    dropped.get(nodes[0][0], 0)) if nodes else 0
            with open(item["parts_glb"], "wb") as f:
                f.write(data)
            with open(item["parts_json"], "w") as f:
                json.dump(report, f, indent=1)

    return PartsExt()


def main():
    pkg = os.environ.get("REPO")
    if not pkg or not os.path.isfile(os.path.join(pkg, "geofunc_run.py")):
        print("geofunc parts runner: $REPO does not name the runtime payload", file=sys.stderr)
        sys.exit(2)
    if "USER" not in os.environ:
        print("geofunc parts runner: launch Blender with $USER set (any value, even empty)",
              file=sys.stderr)
        sys.exit(3)
    sys.dont_write_bytecode = True
    # The environment discipline of the package runner: fixed values
    # in, runtime-read variables out.
    fixed = {"REPO": pkg, "GF_FONT_STORE": os.path.join(pkg, "fonts"),
             "GF_GN_MENU": "strict", "OMP_NUM_THREADS": "1",
             "OPENBLAS_NUM_THREADS": "1", "MKL_NUM_THREADS": "1"}
    for k in list(os.environ):
        if k not in fixed and k.startswith(("GF_", "PROCFUNC_", "EXEC_RESET_", "GNIR_", "PYTHON")):
            os.environ.pop(k, None)
    os.environ.update(fixed)
    # sys.path: the payload plus Blender's own entries only.
    import bpy
    root = os.path.dirname(os.path.realpath(bpy.app.binary_path)) + os.sep
    keep = [p for p in sys.path if p and os.path.realpath(p).startswith(root)]
    sys.path[:] = [pkg] + keep

    argv = list(sys.argv[sys.argv.index("--") + 1:] if "--" in sys.argv else [])
    namespace = "strict"
    if "--namespace" in argv:
        i = argv.index("--namespace")
        namespace = argv[i + 1] if i + 1 < len(argv) else ""
        del argv[i:i + 2]
        if namespace not in NAMESPACES:
            print(f"geofunc parts runner: --namespace {namespace!r}", file=sys.stderr)
            sys.exit(2)
    if "--extra-objects" in argv:
        i = argv.index("--extra-objects")
        extra = os.path.abspath(argv[i + 1]) if i + 1 < len(argv) else ""
        del argv[i:i + 2]
        if not os.path.isfile(os.path.join(extra, ADDON, "__init__.py")):
            print(f"geofunc parts runner: --extra-objects {extra!r}: no {ADDON}/ there",
                  file=sys.stderr)
            sys.exit(2)
        sys.path.insert(1, extra)
    if "--mode" in argv:
        i = argv.index("--mode")
        mode = argv[i + 1] if i + 1 < len(argv) else ""
        del argv[i:i + 2]
        if mode != "exec":
            print(f"geofunc parts runner: --mode {mode!r}: parts mode is an exec-mode export",
                  file=sys.stderr)
            sys.exit(2)
    sys.path.insert(0, os.path.join(pkg, "tools"))
    import exec_worker as EW
    EW.main(argv + ["--profile", PROFILE, "--mode", "exec", "--namespace", namespace],
            ext=make_ext(EW))


if __name__ == "__main__":
    main()
