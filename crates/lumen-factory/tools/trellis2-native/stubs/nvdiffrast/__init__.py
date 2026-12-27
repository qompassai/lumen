"""lumen-owned nvdiffrast stub (fail-closed).

This package exists so that ``import nvdiffrast`` inside the
TRELLIS.2 tree resolves to a lumen-owned stub whose raster entry
points RAISE if called, instead of the real (absent, deliberately
uninstalled) nvdiffrast package. The lumen runner prepends this
stub's parent directory to its own sys.path only; the stub is
never installed into any environment.

Why: o_voxel's ``postprocess`` module imports
``nvdiffrast.torch`` unguarded at module import time, so the
TRELLIS.2 shape decoder cannot even be imported without
*something* named nvdiffrast. The runner never calls a raster
entry point (it writes its own GLB and never calls
``postprocess.to_glb``); if any code path ever does, this stub
turns it into a loud, named failure instead of a silent wrong
result.
"""

__lumen_stub__ = True

__all__ = ["torch"]
